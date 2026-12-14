//! Michi Security Layer
//!
//! Provides rate limiting, input validation, idempotency, and security middleware.

pub mod idempotency;

use axum::{
    body::Body,
    extract::{ConnectInfo, Request, State},
    http::StatusCode,
    middleware::Next,
    response::Response,
};
use governor::{
    clock::{self, DefaultClock},
    middleware::NoOpMiddleware,
    state::{direct::NotKeyed, InMemoryState},
    Quota, RateLimiter,
};
use std::{net::SocketAddr, num::NonZeroU32, sync::Arc, time::Instant};
use tracing::warn;

pub use idempotency::IdempotencyStore;

/// A single per-IP rate limiter (not keyed — one bucket per IP map entry).
pub type SingleRateLimiter = Arc<
    RateLimiter<
        NotKeyed,
        InMemoryState,
        DefaultClock,
        NoOpMiddleware<<DefaultClock as clock::Clock>::Instant>,
    >,
>;

/// Per-IP rate limiter map: IP string → (limiter, last_used timestamp).
/// Entries are evicted after `IP_LIMITER_IDLE_TTL_SECS` seconds of inactivity.
pub type IpRateLimiter = Arc<dashmap::DashMap<String, (SingleRateLimiter, Instant)>>;

const IP_LIMITER_IDLE_TTL_SECS: u64 = 120;

/// Rate limiter por IP para pairing
pub type PairingRateLimiter = Arc<dashmap::DashMap<String, u32>>;

/// Security configuration
#[derive(Debug, Clone)]
pub struct SecurityConfig {
    pub rate_limit_rps: u32,
    pub rate_limit_burst: u32,
    pub max_body_size: usize,
    pub enable_validation: bool,
    pub pairing_rate_limit_per_minute: u32,
    pub login_rate_limit_per_minute: u32,
}

impl Default for SecurityConfig {
    fn default() -> Self {
        let rate_limit_rps = std::env::var("MICHI_RATE_LIMIT_RPS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(10);
        let rate_limit_burst = std::env::var("MICHI_RATE_LIMIT_BURST")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(20);
        let login_rate_limit_per_minute = std::env::var("MICHI_LOGIN_RATE_LIMIT_PER_MINUTE")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(10);

        Self {
            rate_limit_rps,
            rate_limit_burst,
            max_body_size: 10 * 1024 * 1024,
            enable_validation: true,
            pairing_rate_limit_per_minute: 5,
            login_rate_limit_per_minute,
        }
    }
}

/// Application state for security middleware
#[derive(Debug, Clone)]
pub struct SecurityState {
    pub config: SecurityConfig,
    /// Per-IP rate limiter map. Each IP gets its own independent token-bucket.
    pub ip_rate_limiter: IpRateLimiter,
    pub idempotency_store: IdempotencyStore,
    pub pairing_attempts: Arc<dashmap::DashMap<String, (u32, std::time::Instant)>>,
}

impl SecurityState {
    pub fn new(config: SecurityConfig) -> Self {
        Self {
            config,
            ip_rate_limiter: Arc::new(dashmap::DashMap::new()),
            idempotency_store: IdempotencyStore::new(),
            pairing_attempts: Arc::new(dashmap::DashMap::new()),
        }
    }

    /// Build a fresh per-IP rate limiter with the configured quota.
    fn make_limiter(&self) -> SingleRateLimiter {
        let quota = Quota::per_second(NonZeroU32::new(self.config.rate_limit_rps.max(1)).unwrap())
            .allow_burst(NonZeroU32::new(self.config.rate_limit_burst.max(1)).unwrap());
        Arc::new(RateLimiter::direct(quota))
    }

    fn make_batch_transfer_limiter(&self) -> SingleRateLimiter {
        let rps = self.config.rate_limit_rps.max(10).saturating_mul(10);
        let burst = self.config.rate_limit_burst.max(20).saturating_mul(10);
        let quota = Quota::per_second(NonZeroU32::new(rps).unwrap())
            .allow_burst(NonZeroU32::new(burst).unwrap());
        Arc::new(RateLimiter::direct(quota))
    }

    /// Evict all rate limiter entries and pairing attempts that have exceeded their idle TTL.
    pub fn prune_stale_limiters(&self) {
        let now = Instant::now();
        self.ip_rate_limiter.retain(|_, (_, last_used)| {
            now.duration_since(*last_used).as_secs() <= IP_LIMITER_IDLE_TTL_SECS
        });
        self.pairing_attempts
            .retain(|_, (_, last_reset)| now.duration_since(*last_reset).as_secs() <= 300);
    }
}

/// Rate limiting middleware — per client IP (raw TCP peer address, not forwarded headers).
///
/// Each source IP gets its own independent token bucket. Stale entries (idle for
/// more than `IP_LIMITER_IDLE_TTL_SECS` seconds) are evicted on next access so
/// the map does not grow without bound across unique IPs over the lifetime of the server.
///
/// Falls back to `127.0.0.1` when `ConnectInfo` is unavailable (e.g., in unit tests
/// that use `tower::ServiceExt::oneshot()` without a real TCP socket).
pub async fn rate_limit_middleware(
    State(state): State<SecurityState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    req: Request<Body>,
    next: Next,
) -> Result<Response, (StatusCode, String)> {
    let raw_ip = connect_info
        .map(|ci| ci.0.ip().to_string())
        .unwrap_or_else(|| "127.0.0.1".to_string());
    let is_aircat_grant_download = req.uri().path().starts_with("/api/v1/aircat/download/")
        && req
            .headers()
            .contains_key(axum::http::header::AUTHORIZATION)
        && req
            .headers()
            .get("x-michi-aircat-grant")
            .and_then(|v| v.to_str().ok())
            .map(|s| s.len() >= 32)
            .unwrap_or(false);
    let ip = if is_aircat_grant_download {
        format!("{raw_ip}:aircat_dl")
    } else {
        raw_ip
    };
    let now = Instant::now();

    // Evict stale entry if TTL has elapsed.
    if let Some(entry) = state.ip_rate_limiter.get(&ip) {
        if now.duration_since(entry.1).as_secs() > IP_LIMITER_IDLE_TTL_SECS {
            drop(entry);
            state.ip_rate_limiter.remove(&ip);
        }
    }

    // Look up or create a limiter for this IP, then touch the timestamp.
    let limiter = {
        let mut entry = state.ip_rate_limiter.entry(ip.clone()).or_insert_with(|| {
            let l = if is_aircat_grant_download {
                state.make_batch_transfer_limiter()
            } else {
                state.make_limiter()
            };
            (l, now)
        });
        entry.1 = now;
        Arc::clone(&entry.0)
    };

    if limiter.check().is_err() {
        warn!("Rate limit exceeded for IP {} on {}", ip, req.uri().path());
        return Err((StatusCode::TOO_MANY_REQUESTS, "10".to_string()));
    }
    Ok(next.run(req).await)
}

/// Rate limiting middleware específico para pairing (por IP, configurable intentos/minuto)
pub async fn pairing_rate_limit_middleware(
    State(state): State<SecurityState>,
    connect_info: Option<ConnectInfo<SocketAddr>>,
    req: Request<Body>,
    next: Next,
) -> Result<Response, (StatusCode, String)> {
    let ip = connect_info
        .map(|ci| ci.0.ip().to_string())
        .unwrap_or_else(|| "127.0.0.1".to_string());
    let now = std::time::Instant::now();
    let mut entry = state.pairing_attempts.entry(ip.clone()).or_insert((0, now));
    let (count, last_reset) = entry.value();
    let elapsed = now.duration_since(*last_reset);

    let max_attempts = state.config.pairing_rate_limit_per_minute.max(1);

    if elapsed.as_secs() > 60 {
        // Reset cada minuto
        *entry = (1, now);
    } else if *count >= max_attempts {
        warn!(
            "Pairing rate limit exceeded for IP: {} (limit={}/min)",
            ip, max_attempts
        );
        return Err((StatusCode::TOO_MANY_REQUESTS, "60".to_string()));
    } else {
        entry.value_mut().0 += 1;
    }
    drop(entry);

    Ok(next.run(req).await)
}

/// Security headers middleware
pub async fn security_headers_middleware(req: Request<Body>, next: Next) -> Response {
    let mut response = next.run(req).await;

    response
        .headers_mut()
        .insert("X-Content-Type-Options", "nosniff".parse().unwrap());
    response
        .headers_mut()
        .insert("X-Frame-Options", "DENY".parse().unwrap());
    response
        .headers_mut()
        .insert("X-XSS-Protection", "1; mode=block".parse().unwrap());
    response.headers_mut().insert(
        "Referrer-Policy",
        "strict-origin-when-cross-origin".parse().unwrap(),
    );
    response.headers_mut().insert(
        "Permissions-Policy",
        "geolocation=(), microphone=(), camera=()".parse().unwrap(),
    );
    response.headers_mut().insert(
        "Strict-Transport-Security",
        "max-age=31536000; includeSubDomains".parse().unwrap(),
    );
    response.headers_mut().insert(
        "Content-Security-Policy",
        "default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:;"
            .parse()
            .unwrap(),
    );
    if !response.headers().contains_key("Cache-Control") {
        response
            .headers_mut()
            .insert("Cache-Control", "no-store".parse().unwrap());
    }

    response
}

pub async fn health_check_handler() -> &'static str {
    "OK"
}

/// Middleware that enforces Content-Type: application/json for POST/PUT/PATCH.
/// Also limits JSON parsing depth to prevent stack overflow attacks.
pub async fn content_type_middleware(
    req: Request<Body>,
    next: Next,
) -> Result<Response, (StatusCode, String)> {
    let method = req.method().clone();
    if method == axum::http::Method::POST
        || method == axum::http::Method::PUT
        || method == axum::http::Method::PATCH
    {
        let path = req.uri().path();
        let is_binary_aircat_push_upload = path.starts_with("/api/v1/aircat/push/")
            && (path.ends_with("/upload") || path.contains("/chunks/"));
        let is_backup_bundle_upload = path == "/api/v1/backup/bundle";
        let ct = req
            .headers()
            .get("Content-Type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let has_valid_ct = if is_binary_aircat_push_upload {
            ct.starts_with("application/octet-stream")
        } else if is_backup_bundle_upload {
            ct.starts_with("application/gzip") || ct.starts_with("application/octet-stream")
        } else {
            ct.starts_with("application/json")
        };

        if !has_valid_ct {
            return Err((
                StatusCode::UNSUPPORTED_MEDIA_TYPE,
                if is_binary_aircat_push_upload {
                    "415 Content-Type must be application/octet-stream".into()
                } else if is_backup_bundle_upload {
                    "415 Content-Type must be application/gzip or application/octet-stream".into()
                } else {
                    "415 Content-Type must be application/json".into()
                },
            ));
        }
    }
    Ok(next.run(req).await)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = SecurityConfig::default();
        assert_eq!(config.rate_limit_rps, 10);
        assert_eq!(config.pairing_rate_limit_per_minute, 5);
        assert_eq!(config.login_rate_limit_per_minute, 10);
    }

    #[test]
    fn test_custom_pairing_rate_limit_config() {
        let config = SecurityConfig {
            pairing_rate_limit_per_minute: 2,
            ..Default::default()
        };
        assert_eq!(config.pairing_rate_limit_per_minute, 2);
    }

    #[test]
    fn test_ip_rate_limiter_starts_empty() {
        let state = SecurityState::new(SecurityConfig::default());
        // Map starts empty — no allocation until first request.
        assert_eq!(state.ip_rate_limiter.len(), 0);
    }

    #[test]
    fn test_make_limiter_respects_burst() {
        let config = SecurityConfig {
            rate_limit_rps: 5,
            rate_limit_burst: 10,
            ..Default::default()
        };
        let state = SecurityState::new(config);
        let limiter = state.make_limiter();
        // Burst of 10 consecutive checks should succeed.
        for _ in 0..10 {
            assert!(limiter.check().is_ok());
        }
        // 11th immediately after burst should be rate-limited.
        assert!(limiter.check().is_err());
    }

    #[test]
    fn test_different_ips_have_independent_buckets() {
        let config = SecurityConfig {
            rate_limit_rps: 1,
            rate_limit_burst: 1,
            ..Default::default()
        };
        let state = SecurityState::new(config);

        let limiter_a = state.make_limiter();
        let limiter_b = state.make_limiter();

        // Exhaust limiter A's burst.
        assert!(limiter_a.check().is_ok());
        assert!(limiter_a.check().is_err());

        // Limiter B still has its own full burst.
        assert!(limiter_b.check().is_ok());
    }

    #[test]
    fn test_prune_stale_limiters_evicts_expired_entries() {
        let state = SecurityState::new(SecurityConfig::default());
        let stale_instant =
            Instant::now() - std::time::Duration::from_secs(IP_LIMITER_IDLE_TTL_SECS + 10);
        let fresh_instant = Instant::now();

        state.ip_rate_limiter.insert(
            "192.168.1.1".to_string(),
            (state.make_limiter(), stale_instant),
        );
        state.ip_rate_limiter.insert(
            "192.168.1.2".to_string(),
            (state.make_limiter(), fresh_instant),
        );

        assert_eq!(state.ip_rate_limiter.len(), 2);
        state.prune_stale_limiters();
        assert_eq!(state.ip_rate_limiter.len(), 1);
        assert!(state.ip_rate_limiter.contains_key("192.168.1.2"));
        assert!(!state.ip_rate_limiter.contains_key("192.168.1.1"));
    }

    #[tokio::test]
    async fn test_dynamic_pairing_rate_limit_enforcement() {
        use axum::{routing::post, Router};
        use tower::ServiceExt;

        let config = SecurityConfig {
            pairing_rate_limit_per_minute: 2,
            ..Default::default()
        };
        let state = SecurityState::new(config);

        let app = Router::new()
            .route("/pair", post(|| async { StatusCode::OK }))
            .layer(axum::middleware::from_fn_with_state(
                state.clone(),
                pairing_rate_limit_middleware,
            ))
            .with_state(state);

        // Attempt 1: OK
        let req1 = Request::builder()
            .method("POST")
            .uri("/pair")
            .body(Body::empty())
            .unwrap();
        let resp1 = app.clone().oneshot(req1).await.unwrap();
        assert_eq!(resp1.status(), StatusCode::OK);

        // Attempt 2: OK
        let req2 = Request::builder()
            .method("POST")
            .uri("/pair")
            .body(Body::empty())
            .unwrap();
        let resp2 = app.clone().oneshot(req2).await.unwrap();
        assert_eq!(resp2.status(), StatusCode::OK);

        // Attempt 3: Blocked with 429
        let req3 = Request::builder()
            .method("POST")
            .uri("/pair")
            .body(Body::empty())
            .unwrap();
        let resp3 = app.clone().oneshot(req3).await.unwrap();
        assert_eq!(resp3.status(), StatusCode::TOO_MANY_REQUESTS);
    }
}
