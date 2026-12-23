//! Cross-cutting HTTP hardening shared by the API and media routers:
//! security headers, per-client rate limits, request-body timeouts, compression
//! and graceful shutdown on SIGINT/SIGTERM.
use axum::{
    body::Body,
    extract::State,
    http::{header, HeaderName, HeaderValue, Request, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
    Router,
};
use governor::{clock::DefaultClock, state::keyed::DashMapStateStore, Quota, RateLimiter};
use std::{num::NonZeroU32, sync::Arc, time::Duration};
use tower_http::{
    compression::{predicate::{NotForContentType, Predicate, SizeAbove}, CompressionLayer},
    set_header::SetResponseHeaderLayer,
    timeout::RequestBodyTimeoutLayer,
};

type Keyed = RateLimiter<String, DashMapStateStore<String>, DefaultClock>;

/// Per-client limits. Clients are identified by Cloudflare's `CF-Connecting-IP`
/// (the services listen on loopback only, behind the tunnel); direct loopback
/// callers such as the SSH tunnel share one bucket.
#[derive(Clone)]
pub struct Limits {
    general: Arc<Keyed>,
    auth: Arc<Keyed>,
    /// Preview lookups without an account.
    guest: Arc<Keyed>,
}

const GUEST_LOOKUPS_PER_MINUTE: u32 = 120;

impl Limits {
    pub fn new(general_per_second: u32, general_burst: u32, auth_per_minute: u32) -> Self {
        let nz = |v: u32| NonZeroU32::new(v.max(1)).unwrap();
        Self {
            general: Arc::new(RateLimiter::dashmap(
                Quota::per_second(nz(general_per_second)).allow_burst(nz(general_burst)),
            )),
            auth: Arc::new(RateLimiter::dashmap(
                Quota::per_minute(nz(auth_per_minute)).allow_burst(nz(auth_per_minute)),
            )),
            guest: Arc::new(RateLimiter::dashmap(Quota::per_minute(nz(GUEST_LOOKUPS_PER_MINUTE)))),
        }
    }

    /// Defaults sized for a desktop catalog client; override with
    /// `RATE_LIMIT_PER_SECOND`, `RATE_LIMIT_BURST`, `AUTH_RATE_LIMIT_PER_MINUTE`.
    pub fn from_env() -> Self {
        let read = |key: &str, default: u32| {
            std::env::var(key).ok().and_then(|v| v.parse().ok()).unwrap_or(default)
        };
        Self::new(
            read("RATE_LIMIT_PER_SECOND", 30),
            read("RATE_LIMIT_BURST", 120),
            read("AUTH_RATE_LIMIT_PER_MINUTE", 20),
        )
    }
}

fn client_key(request: &Request<Body>) -> String {
    request
        .headers()
        .get("cf-connecting-ip")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim().to_owned())
        .filter(|v| !v.is_empty() && v.len() <= 64)
        .unwrap_or_else(|| "local".into())
}

pub async fn rate_limit(State(limits): State<Limits>, request: Request<Body>, next: Next) -> Response {
    let mut key = client_key(&request);
    let path = request.uri().path();
    // Renewing a session has its own allowance: an app stuck retrying a dead
    // one must not use up the requests its user needs to sign in again.
    if path == "/v1/auth/session/refresh" {
        key.push_str("|refresh");
    }
    if path == "/v1/support/reports" {
        key.push_str("|report");
    }
    let limiter = if path.starts_with("/v1/auth/") || path == "/v1/support/reports" {
        &limits.auth
    } else if path == "/v1/previews/lookup" && !request.headers().contains_key(header::AUTHORIZATION) {
        &limits.guest
    } else {
        &limits.general
    };
    if limiter.check_key(&key).is_err() {
        let mut response = (
            StatusCode::TOO_MANY_REQUESTS,
            axum::Json(serde_json::json!({"code":"RATE_LIMITED","error":"Too many requests. Try again shortly."})),
        )
            .into_response();
        response.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("5"));
        return response;
    }
    next.run(request).await
}

/// Apply headers, rate limiting and body timeouts. `compress` is false for the
/// media router: audio is already compressed and range responses must stay byte-exact.
pub fn harden(router: Router, limits: Limits, compress: bool) -> Router {
    let header = |name: &'static str, value: &'static str| {
        SetResponseHeaderLayer::if_not_present(HeaderName::from_static(name), HeaderValue::from_static(value))
    };
    let router = router
        .layer(axum::middleware::from_fn_with_state(limits, rate_limit))
        .layer(RequestBodyTimeoutLayer::new(Duration::from_secs(30)))
        .layer(header("x-content-type-options", "nosniff"))
        .layer(header("x-frame-options", "DENY"))
        .layer(header("referrer-policy", "no-referrer"))
        .layer(header("cross-origin-resource-policy", "same-site"))
        .layer(header("strict-transport-security", "max-age=31536000; includeSubDomains"))
        .layer(header("permissions-policy", "camera=(), microphone=(), geolocation=()"));
    if !compress {
        return router;
    }
    // Skip event streams (long-lived SSE must flush immediately) and tiny bodies.
    let predicate = SizeAbove::new(1024)
        .and(NotForContentType::new("text/event-stream"))
        .and(NotForContentType::IMAGES)
        .and(NotForContentType::GRPC);
    router.layer(CompressionLayer::new().br(true).gzip(true).compress_when(predicate))
}

/// Resolves on SIGINT or SIGTERM so Docker stops drain in-flight requests.
pub async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        if let Ok(mut signal) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            signal.recv().await;
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        _ = ctrl_c => {},
        _ = terminate => {},
    }
    tracing::info!("Shutdown signal received; draining requests");
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;
    use tower::ServiceExt;

    fn app(limits: Limits) -> Router {
        let big = "x".repeat(4096);
        harden(
            Router::new()
                .route("/v1/auth/config", get(|| async { "ok" }))
                .route("/v1/catalog", get(move || async move { ([(header::CONTENT_TYPE, "application/json")], big) })),
            limits,
            true,
        )
    }

    fn get_req(path: &str, ip: &str) -> Request<Body> {
        Request::get(path).header("cf-connecting-ip", ip).header("accept-encoding", "br, gzip").body(Body::empty()).unwrap()
    }

    #[tokio::test]
    async fn adds_security_headers_and_compresses_json() {
        let response = app(Limits::new(100, 100, 100)).oneshot(get_req("/v1/catalog", "1.1.1.1")).await.unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let h = response.headers();
        assert_eq!(h["x-content-type-options"], "nosniff");
        assert_eq!(h["x-frame-options"], "DENY");
        assert!(h.contains_key("strict-transport-security"));
        assert_eq!(h[header::CONTENT_ENCODING], "br");
    }

    #[tokio::test]
    async fn stuck_session_renewals_do_not_block_sign_in() {
        let app = app(Limits::new(100, 100, 3));
        let mut last = StatusCode::OK;
        for _ in 0..4 {
            last = app.clone().oneshot(get_req("/v1/auth/session/refresh", "4.4.4.4")).await.unwrap().status();
        }
        assert_eq!(last, StatusCode::TOO_MANY_REQUESTS);
        let config = app.oneshot(get_req("/v1/auth/config", "4.4.4.4")).await.unwrap();
        assert_eq!(config.status(), StatusCode::OK);
    }

    #[tokio::test]
    async fn limits_auth_bursts_per_client_without_affecting_others() {
        let app = app(Limits::new(100, 100, 3));
        for _ in 0..3 {
            let ok = app.clone().oneshot(get_req("/v1/auth/config", "2.2.2.2")).await.unwrap();
            assert_eq!(ok.status(), StatusCode::OK);
        }
        let limited = app.clone().oneshot(get_req("/v1/auth/config", "2.2.2.2")).await.unwrap();
        assert_eq!(limited.status(), StatusCode::TOO_MANY_REQUESTS);
        assert!(limited.headers().contains_key(header::RETRY_AFTER));
        let other = app.oneshot(get_req("/v1/auth/config", "3.3.3.3")).await.unwrap();
        assert_eq!(other.status(), StatusCode::OK);
    }
}
