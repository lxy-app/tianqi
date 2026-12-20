use std::{
    collections::{BTreeSet, HashMap},
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use axum::{
    Router,
    body::Body,
    extract::{ConnectInfo, State},
    http::{HeaderMap, Request},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};

use super::{handler, middleware as auth_middleware};
use crate::{adapter::inbound::http::control::error::ApiError, state::AppState};

const ATTEMPTS_PER_WINDOW: u32 = 20;
const MAX_TRACKED_CLIENTS: usize = 1024;

#[derive(Clone)]
struct AuthThrottle {
    state: Arc<Mutex<ThrottleState>>,
    trusted_proxies: Arc<BTreeSet<IpAddr>>,
}

struct ThrottleState {
    windows: HashMap<Option<IpAddr>, ThrottleWindow>,
}

#[derive(Clone, Copy)]
struct ThrottleWindow {
    started_at: Instant,
    count: u32,
}

impl AuthThrottle {
    fn allow(&self, client: Option<IpAddr>) -> bool {
        let now = Instant::now();
        let Ok(mut state) = self.state.lock() else {
            return false;
        };
        state
            .windows
            .retain(|_, window| now.duration_since(window.started_at) < Duration::from_secs(10));

        let key =
            if state.windows.len() >= MAX_TRACKED_CLIENTS && !state.windows.contains_key(&client) {
                None
            } else {
                client
            };
        if state.windows.len() >= MAX_TRACKED_CLIENTS && !state.windows.contains_key(&key) {
            return false;
        }
        let window = state.windows.entry(key).or_insert(ThrottleWindow {
            started_at: now,
            count: 0,
        });
        if window.count >= ATTEMPTS_PER_WINDOW {
            return false;
        }
        window.count += 1;
        true
    }
}

fn request_client_ip(
    headers: &HeaderMap,
    peer: Option<IpAddr>,
    trusted_proxies: &BTreeSet<IpAddr>,
) -> Option<IpAddr> {
    let peer = peer?;
    if !trusted_proxies.contains(&peer) {
        return Some(peer);
    }
    headers
        .get("x-forwarded-for")
        .and_then(|value| value.to_str().ok())
        .and_then(|value| value.split(',').next())
        .and_then(|value| value.trim().parse::<IpAddr>().ok())
        .or(Some(peer))
}

async fn throttle_authentication(
    State(throttle): State<AuthThrottle>,
    request: Request<Body>,
    next: Next,
) -> Response {
    let peer = request
        .extensions()
        .get::<ConnectInfo<SocketAddr>>()
        .map(|ConnectInfo(address)| address.ip());
    let client = request_client_ip(request.headers(), peer, &throttle.trusted_proxies);
    if throttle.allow(client) {
        next.run(request).await
    } else {
        ApiError::too_many_requests().into_response()
    }
}

pub(crate) fn router(state: AppState) -> Router<AppState> {
    let throttle = AuthThrottle {
        state: Arc::new(Mutex::new(ThrottleState {
            windows: HashMap::new(),
        })),
        trusted_proxies: Arc::new(state.http_auth().trusted_proxies.clone()),
    };

    Router::new()
        .route("/login", get(handler::login))
        .route("/callback", get(handler::callback))
        .layer(middleware::from_fn_with_state(
            throttle,
            throttle_authentication,
        ))
        .route("/session", get(handler::current_session))
        .route(
            "/logout",
            post(handler::logout).layer(middleware::from_fn_with_state(
                state,
                auth_middleware::verify_logout_origin,
            )),
        )
        .layer(middleware::from_fn(auth_middleware::no_store))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn throttle() -> AuthThrottle {
        AuthThrottle {
            state: Arc::new(Mutex::new(ThrottleState {
                windows: HashMap::new(),
            })),
            trusted_proxies: Arc::new(BTreeSet::new()),
        }
    }

    #[test]
    fn forwarded_client_is_only_accepted_from_a_trusted_proxy() {
        let proxy: IpAddr = "10.0.0.1".parse().expect("valid proxy IP");
        let client: IpAddr = "203.0.113.10".parse().expect("valid client IP");
        let other: IpAddr = "203.0.113.11".parse().expect("valid other IP");
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            format!("{client}, {proxy}").parse().expect("valid header"),
        );
        let trusted = BTreeSet::from([proxy]);

        assert_eq!(
            request_client_ip(&headers, Some(proxy), &trusted),
            Some(client)
        );
        assert_eq!(
            request_client_ip(&headers, Some(other), &trusted),
            Some(other)
        );

        headers.insert(
            "x-forwarded-for",
            format!("{other}, {proxy}").parse().expect("valid header"),
        );
        assert_eq!(
            request_client_ip(&headers, Some(proxy), &trusted),
            Some(other)
        );
    }

    #[test]
    fn capacity_pressure_does_not_reset_existing_clients() {
        let throttle = throttle();
        let existing: IpAddr = "203.0.113.1".parse().expect("valid IP");
        for _ in 0..ATTEMPTS_PER_WINDOW {
            assert!(throttle.allow(Some(existing)));
        }
        for index in 2..=MAX_TRACKED_CLIENTS {
            let client: IpAddr = format!("198.51.{}.{}", index / 256, index % 256)
                .parse()
                .expect("valid test IP");
            assert!(throttle.allow(Some(client)));
        }

        assert!(!throttle.allow(Some(existing)));
    }
}
