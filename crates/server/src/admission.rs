//! Request admission: the distributed (Redis) limiter middleware, the
//! in-process rate limiter and the client address the limits count by.

use super::*;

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
            let subject = request
                .headers()
                .get(header::AUTHORIZATION)
                .and_then(|value| value.to_str().ok())
                .filter(|v| v.len() <= 256)
                .map(session_hash)
                .unwrap_or_else(|| "anonymous".into());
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

/// Records one use of `key` and says whether it was allowed: at most `count`
/// uses within the last `period`, counted in this process. A refused use is
/// not recorded.
pub(crate) fn allow_rate(state: &AppState, key: &str, count: usize, period: Duration) -> bool {
    let now = Instant::now();
    let mut limiter = match state.limiter.lock() {
        Ok(value) => value,
        Err(poisoned) => poisoned.into_inner(),
    };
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

/// Whether `key` already has `count` uses within the last `period`, the
/// window of `allow_rate`, without recording one. A limit on failures asks
/// this first and records each failure with `allow_rate`.
pub(crate) fn rate_exhausted(state: &AppState, key: &str, count: usize, period: Duration) -> bool {
    let now = Instant::now();
    let limiter = match state.limiter.lock() {
        Ok(value) => value,
        Err(poisoned) => poisoned.into_inner(),
    };
    limiter.get(key).is_some_and(|entries| {
        entries
            .iter()
            .filter(|instant| now.duration_since(**instant) <= period)
            .count()
            >= count
    })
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
