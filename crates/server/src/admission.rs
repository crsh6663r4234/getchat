//! Request admission: the distributed (Redis) limiter middleware, the
//! in-process rate limiter and the client address the limits count by.

use super::*;
use axum::extract::ConnectInfo;
use std::net::Ipv6Addr;

/// The longest window any in-process limit uses (the sign-up hour). A key
/// without a use this recent limits nothing any more.
pub(crate) const LONGEST_RATE_WINDOW: Duration = Duration::from_secs(60 * 60);

/// Past this many keys, the in-process limiter forgets the keys that limit
/// nothing any more, so addresses seen once do not pile up.
pub(crate) const LIMITER_SWEEP_THRESHOLD: usize = 10_000;

pub(crate) async fn distributed_admission(
    State(state): State<AppState>,
    request: axum::extract::Request,
    next: axum::middleware::Next,
) -> Response {
    if request.uri().path() == "/health" {
        return next.run(request).await;
    }
    match &state.distributed_limiter {
        Err(_) => return ApiError::unavailable().into_response(),
        Ok(None) if state.require_redis => return ApiError::unavailable().into_response(),
        Ok(None) => {} // Compatibility mode, explicitly not distributed security.
        Ok(Some(limiter)) => {
            let peer = request
                .extensions()
                .get::<ConnectInfo<SocketAddr>>()
                .map(|info| info.0);
            let subject = admission_subject(request.headers(), peer);
            for (scope, identity, count, window) in [
                ("http-global", "global", 200, Duration::from_secs(1)),
                (
                    "http-session",
                    subject.as_str(),
                    600,
                    Duration::from_secs(60),
                ),
            ] {
                match limiter.check(scope, identity, count, window).await {
                    Ok(decision) if decision.allowed => {}
                    Ok(_) => {
                        return ApiError::new(
                            StatusCode::TOO_MANY_REQUESTS,
                            "Çok fazla istek. Biraz sonra tekrar dene.",
                        )
                        .into_response()
                    }
                    Err(_) => return ApiError::unavailable().into_response(),
                }
            }
        }
    }
    next.run(request).await
}

/// Who the `http-session` scope counts a request against: the session in
/// its Authorization header, else its client (`ip:` and the client's limit
/// key), else, when the TCP peer is unknown, one shared "anonymous".
pub(crate) fn admission_subject(headers: &HeaderMap, peer: Option<SocketAddr>) -> String {
    if let Some(authorization) = headers
        .get(header::AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .filter(|value| value.len() <= 256)
    {
        return session_hash(authorization);
    }
    match peer {
        Some(peer) => format!("ip:{}", client_limit_key(client_ip(peer, headers))),
        None => "anonymous".into(),
    }
}

/// Records one use of `key` and says whether it was allowed: at most `count`
/// uses within the last `period` (at most `LONGEST_RATE_WINDOW`), counted in
/// this process. A refused use is not recorded.
pub(crate) fn allow_rate(state: &AppState, key: &str, count: usize, period: Duration) -> bool {
    debug_assert!(period <= LONGEST_RATE_WINDOW);
    let now = Instant::now();
    let mut limiter = match state.limiter.lock() {
        Ok(value) => value,
        Err(poisoned) => poisoned.into_inner(),
    };
    if limiter.len() > LIMITER_SWEEP_THRESHOLD {
        limiter.retain(|_, entries| {
            entries
                .back()
                .is_some_and(|newest| now.duration_since(*newest) <= LONGEST_RATE_WINDOW)
        });
    }
    let entries = limiter.entry(key.to_owned()).or_default();
    while entries
        .front()
        .is_some_and(|instant| now.duration_since(*instant) > period)
    {
        entries.pop_front();
    }
    if entries.len() >= count {
        return false;
    }
    entries.push_back(now);
    true
}

/// How many of `react`, `edit`, `friendRequest`, `friendRespond` and
/// `friendRemove` one user may do per minute, all connections together (R17).
const ACTIONS_PER_MINUTE: usize = 30;

/// Records one such action of `user_id`; false when the allowance is used up.
pub(crate) fn allow_action(state: &AppState, user_id: i64) -> bool {
    allow_rate(
        state,
        &format!("act:{user_id}"),
        ACTIONS_PER_MINUTE,
        Duration::from_secs(60),
    )
}

/// Gives back one use of `key` that `allow_rate` recorded, for an attempt
/// that turned out not to count (a limit on failures records each attempt
/// first, so attempts at the same time cannot all pass, and gives back the
/// ones that succeed).
pub(crate) fn refund_rate(state: &AppState, key: &str) {
    let mut limiter = match state.limiter.lock() {
        Ok(value) => value,
        Err(poisoned) => poisoned.into_inner(),
    };
    if let Some(entries) = limiter.get_mut(key) {
        entries.pop_back();
    }
}

/// What the per-client limits count a client address by: an IPv4 address
/// itself, an IPv4-mapped IPv6 address as its IPv4 address, and any other
/// IPv6 address by its /64, which a provider gives one household or server.
pub(crate) fn client_limit_key(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(ip) => ip.to_string(),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(mapped) => mapped.to_string(),
            None => {
                let [a, b, c, d, ..] = ip.segments();
                format!("{}/64", Ipv6Addr::new(a, b, c, d, 0, 0, 0, 0))
            }
        },
    }
}

/// The client a request counts against for the limits (PROTOCOL "Client
/// IP"): the TCP peer. A peer on a loopback or private address is a reverse
/// proxy or tunnel in front of the server, so the client is the last valid
/// address in X-Forwarded-For (the one that proxy added), else
/// CF-Connecting-IP, else X-Real-IP, else the peer. A client that connects
/// directly cannot pick its address with these headers.
pub(crate) fn client_ip(peer: SocketAddr, headers: &HeaderMap) -> IpAddr {
    let peer = peer.ip();
    if !is_loopback_or_private(peer) {
        return peer;
    }
    headers
        .get_all("x-forwarded-for")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(','))
        .filter_map(|entry| entry.trim().parse::<IpAddr>().ok())
        .next_back()
        .or_else(|| header_ip(headers, "cf-connecting-ip"))
        .or_else(|| header_ip(headers, "x-real-ip"))
        .unwrap_or(peer)
}

/// The address in header `name`, when it holds one.
fn header_ip(headers: &HeaderMap, name: &str) -> Option<IpAddr> {
    headers.get(name)?.to_str().ok()?.trim().parse().ok()
}

/// IPv4 loopback, private and link-local; IPv6 loopback, fc00::/7 and
/// fe80::/10; and the IPv4-mapped forms of the IPv4 ones.
fn is_loopback_or_private(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => match ip.to_ipv4_mapped() {
            Some(mapped) => is_loopback_or_private(IpAddr::V4(mapped)),
            None => ip.is_loopback() || ip.is_unique_local() || ip.is_unicast_link_local(),
        },
    }
}
