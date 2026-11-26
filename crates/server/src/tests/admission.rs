//! What the limits count by and how the in-process limiter forgets.

use super::*;
use axum::http::HeaderValue;

#[test]
fn client_limit_key_rules() {
    let key = |address: &str| client_limit_key(address.parse().unwrap());
    assert_eq!(key("203.0.113.5"), "203.0.113.5");
    // An IPv4-mapped IPv6 address is its IPv4 address.
    assert_eq!(key("::ffff:203.0.113.5"), "203.0.113.5");
    // IPv6 counts by the /64.
    assert_eq!(key("2001:db8:5:6::1"), "2001:db8:5:6::/64");
    assert_eq!(key("2001:db8:5:6:ffff:1:2:3"), "2001:db8:5:6::/64");
    assert_eq!(key("2001:db8:5:7::1"), "2001:db8:5:7::/64");
    assert_eq!(key("::1"), "::/64");
}

#[test]
fn admission_subject_rules() {
    let proxy: SocketAddr = "127.0.0.1:4000".parse().unwrap();
    let public: SocketAddr = "[2001:db8:5:6::9]:4000".parse().unwrap();
    let mut forwarded = HeaderMap::new();
    forwarded.insert("x-forwarded-for", HeaderValue::from_static("198.51.100.7"));

    // A request without a session counts by its client.
    assert_eq!(
        admission_subject(&forwarded, Some(proxy)),
        "ip:198.51.100.7"
    );
    assert_eq!(
        admission_subject(&forwarded, Some(public)),
        "ip:2001:db8:5:6::/64"
    );
    // Without the TCP peer there is no client to count by.
    assert_eq!(admission_subject(&forwarded, None), "anonymous");

    // A request with a session counts by the session, wherever it comes from.
    let mut with_session = forwarded.clone();
    with_session.insert(
        header::AUTHORIZATION,
        HeaderValue::from_static("Bearer abc"),
    );
    assert_eq!(
        admission_subject(&with_session, Some(proxy)),
        session_hash("Bearer abc")
    );
    assert_eq!(
        admission_subject(&with_session, None),
        session_hash("Bearer abc")
    );
}

#[tokio::test]
async fn limiter_forgets_idle_keys_past_the_threshold() {
    let server = TestServer::start().await;
    let state = server.state();
    let idle = Instant::now()
        .checked_sub(LONGEST_RATE_WINDOW + Duration::from_secs(1))
        .expect("the clock goes back an hour");
    {
        let mut limiter = state.limiter.lock().unwrap();
        for index in 0..LIMITER_SWEEP_THRESHOLD {
            limiter.insert(format!("idle:{index}"), VecDeque::from([idle]));
        }
        limiter.insert("recent".into(), VecDeque::from([idle, Instant::now()]));
    }
    assert!(allow_rate(state, "new", 1, Duration::from_secs(60)));

    let limiter = state.limiter.lock().unwrap();
    let mut kept: Vec<&str> = limiter.keys().map(String::as_str).collect();
    kept.sort_unstable();
    assert_eq!(kept, ["new", "recent"]);
}

#[tokio::test]
async fn limiter_keeps_keys_below_the_threshold() {
    let server = TestServer::start().await;
    let state = server.state();
    let idle = Instant::now()
        .checked_sub(LONGEST_RATE_WINDOW + Duration::from_secs(1))
        .expect("the clock goes back an hour");
    state
        .limiter
        .lock()
        .unwrap()
        .insert("idle".into(), VecDeque::from([idle]));
    assert!(allow_rate(state, "new", 1, Duration::from_secs(60)));
    assert_eq!(state.limiter.lock().unwrap().len(), 2);
}
