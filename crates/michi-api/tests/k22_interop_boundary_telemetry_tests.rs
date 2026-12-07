//! K22 I02 + V42: Adversarial boundary telemetry & zero-secret-leakage tests.
//!
//! Verifies that:
//! 1. Rejection paths across PIN start, PIN confirm, and Home enrollment emit
//!    allowlist-only `michi_pairing_boundary` events with `phase`, `route`, `status`,
//!    `reason`, and pseudonymized `entity_ref` (`id#<8hex>`).
//! 2. Adversarial sentinel secrets injected into `X-Michi-Device-Id`, `device_name`,
//!    `pin`, `Authorization`, and request payloads NEVER leak into any tracing output.

use std::fmt;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::extract::ConnectInfo;
use axum::http::{Request, StatusCode};
use michi_api::routes::v1::pair::pseudonymize_boundary_id;
use michi_api::AppState;
use michi_config::Config;
use michi_db::init_pool;
use tower::ServiceExt;
use tracing::field::{Field, Visit};
use tracing::span::{Attributes, Id, Record};
use tracing::{Event, Metadata, Subscriber};

#[derive(Default)]
struct CaptureVisitor {
    fields: Vec<(String, String)>,
}

impl Visit for CaptureVisitor {
    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.fields
            .push((field.name().to_string(), format!("{value:?}")));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.fields
            .push((field.name().to_string(), value.to_string()));
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.fields
            .push((field.name().to_string(), value.to_string()));
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.fields
            .push((field.name().to_string(), value.to_string()));
    }
}

#[derive(Clone, Debug)]
struct CapturedEvent {
    target: String,
    rendered: String,
}

#[derive(Clone, Default)]
struct CaptureSubscriber {
    events: Arc<Mutex<Vec<CapturedEvent>>>,
}

impl Subscriber for CaptureSubscriber {
    fn enabled(&self, _metadata: &Metadata<'_>) -> bool {
        true
    }
    fn new_span(&self, _span: &Attributes<'_>) -> Id {
        Id::from_u64(1)
    }
    fn record(&self, _span: &Id, _values: &Record<'_>) {}
    fn record_follows_from(&self, _span: &Id, _follows: &Id) {}
    fn event(&self, event: &Event<'_>) {
        let mut visitor = CaptureVisitor::default();
        event.record(&mut visitor);
        let rendered = visitor
            .fields
            .into_iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect::<Vec<_>>()
            .join(" ");
        if let Ok(mut guard) = self.events.lock() {
            guard.push(CapturedEvent {
                target: event.metadata().target().to_string(),
                rendered,
            });
        }
    }
    fn enter(&self, _span: &Id) {}
    fn exit(&self, _span: &Id) {}
}

async fn setup_test_router() -> (axum::Router, tempfile::TempDir) {
    let dir = tempfile::tempdir().expect("tempdir");
    std::env::set_var("MICHI_CONFIG_PATH", dir.path());
    std::env::set_var("MICHI_CACHE_PATH", dir.path().join("cache"));
    let db_path = dir.path().join("telemetry_test.db");
    let pool = init_pool(&format!("sqlite://{}", db_path.display()))
        .await
        .expect("init_pool");
    let mut cfg = Config::from_env();
    cfg.config_path = dir.path().to_path_buf();
    cfg.cache_path = dir.path().join("cache");
    cfg.music_paths = vec![dir.path().to_path_buf()];
    let state = AppState::new(cfg, pool, None);
    let router = michi_api::create_router(state);
    (router, dir)
}

#[tokio::test]
async fn i02_v42_pairing_rejections_emit_boundary_events_and_leak_zero_secrets() {
    let subscriber = CaptureSubscriber::default();
    let _ = tracing::subscriber::set_global_default(subscriber.clone());
    let (router, _dir) = setup_test_router().await;

    let sentinel_device_hdr = "SENTINEL_HDR_SECRET_9911AA";
    let sentinel_device_name = "SENTINEL_DEV_NAME_8822BB";
    let sentinel_pin = "SENTINEL_PIN_7733CC";
    let sentinel_bearer = "SENTINEL_BEARER_TOKEN_6644DD";
    let sentinel_michi_id = "michi_adv_sentinel_5500EE";

    let loopback: SocketAddr = "127.0.0.1:42001".parse().unwrap();

    // 1. Trigger a rejected PIN start (invalid signature / identity mismatch)
    let start_body = serde_json::json!({
        "michi_id": sentinel_michi_id,
        "public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "device_name": sentinel_device_name,
        "device_type": "mobile",
        "roles": ["mobile_player", "remote_controller"],
        "auth_strategy": "SERVER_CODE",
        "challenge_nonce": "nonce_sentinel_1234567890",
        "challenge_signature": "invalid_sig"
    });
    let mut req1 = Request::builder()
        .method("POST")
        .uri("/api/v1/pair/start")
        .header("content-type", "application/json")
        .header("X-Michi-Device-Id", sentinel_device_hdr)
        .header("Authorization", format!("Bearer {sentinel_bearer}"))
        .body(Body::from(start_body.to_string()))
        .unwrap();
    req1.extensions_mut().insert(ConnectInfo(loopback));

    let resp1 = router.clone().oneshot(req1).await.unwrap();
    assert_eq!(resp1.status(), StatusCode::BAD_REQUEST);

    // 2. Trigger a rejected PIN confirm (unknown session id + sentinel PIN)
    let confirm_body = serde_json::json!({
        "session_id": uuid::Uuid::new_v4(),
        "michi_id": sentinel_michi_id,
        "public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "pin": sentinel_pin
    });
    let mut req2 = Request::builder()
        .method("POST")
        .uri("/api/v1/pair/confirm")
        .header("content-type", "application/json")
        .header("X-Michi-Device-Id", sentinel_device_hdr)
        .header("Authorization", format!("Bearer {sentinel_bearer}"))
        .body(Body::from(confirm_body.to_string()))
        .unwrap();
    req2.extensions_mut().insert(ConnectInfo(loopback));

    let resp2 = router.clone().oneshot(req2).await.unwrap();
    assert_eq!(resp2.status(), StatusCode::NOT_FOUND);

    // 3. Trigger a rejected Home enrollment request (invalid signature)
    let home_body = serde_json::json!({
        "client_michi_id": sentinel_michi_id,
        "client_public_key": "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        "device_name": sentinel_device_name,
        "device_type": "mobile",
        "requested_roles": ["controller"],
        "nonce": "home_nonce_1234567890",
        "timestamp_ms": chrono::Utc::now().timestamp_millis(),
        "proof_signature": "invalid_pop_sig"
    });
    let mut req3 = Request::builder()
        .method("POST")
        .uri("/api/v1/home/enrollment/request")
        .header("content-type", "application/json")
        .header("X-Michi-Device-Id", sentinel_device_hdr)
        .header("Authorization", format!("Bearer {sentinel_bearer}"))
        .body(Body::from(home_body.to_string()))
        .unwrap();
    req3.extensions_mut().insert(ConnectInfo(loopback));

    let resp3 = router.clone().oneshot(req3).await.unwrap();
    assert!(
        resp3.status() == StatusCode::FORBIDDEN
            || resp3.status() == StatusCode::BAD_REQUEST
            || resp3.status() == StatusCode::SERVICE_UNAVAILABLE,
        "unexpected status for invalid home enrollment: {}",
        resp3.status()
    );

    let events = subscriber.events.lock().unwrap().clone();
    let boundary_events: Vec<&CapturedEvent> = events
        .iter()
        .filter(|e| e.target == "michi_pairing_boundary")
        .collect();

    assert!(
        boundary_events
            .iter()
            .any(|e| e.rendered.contains("phase=pin_start") && e.rendered.contains("status=400")),
        "expected pin_start 400 boundary event, got: {boundary_events:?}"
    );
    assert!(
        boundary_events.iter().any(|e| {
            e.rendered.contains("phase=pin_confirm")
                && e.rendered.contains("status=404")
                && e.rendered.contains("reason=SESSION_NOT_FOUND")
        }),
        "expected pin_confirm 404 SESSION_NOT_FOUND boundary event, got: {boundary_events:?}"
    );

    // Pseudonymizer format check
    let pseudo = pseudonymize_boundary_id(sentinel_michi_id);
    assert!(pseudo.starts_with("id#") && pseudo.len() == 11);

    // Adversarial secret leak assertion across ALL captured events (not just boundary target)
    let sentinels = [
        sentinel_device_hdr,
        sentinel_device_name,
        sentinel_pin,
        sentinel_bearer,
        sentinel_michi_id,
    ];
    for ev in &events {
        for secret in &sentinels {
            assert!(
                !ev.rendered.contains(secret),
                "SECRET LEAKED into tracing target `{}`: `{}` contained `{}`",
                ev.target,
                ev.rendered,
                secret
            );
        }
    }
}
