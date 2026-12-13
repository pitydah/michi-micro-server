//! KILLCRITIC R1.5 (R15-10) — Real Network Certification Suite
//!
//! Certifies over REAL sockets (UDP loopback + real TCP + real `tokio-rustls` TLS):
//! 1. Real UDP signed discovery + IP/port change preserving cryptographic `michi_id` + tamper rejection.
//! 2. Full strict TLS/SPKI matrix (NO trust-all, NO `danger_accept_invalid_certs`):
//!    - valid CA + matching SAN + matching SPKI pin -> PASS
//!    - valid CA + matching SAN + wrong SPKI pin -> REJECTED
//!    - untrusted CA -> REJECTED
//!    - wrong hostname SAN -> REJECTED
//!    - certificate renewal with SAME key (same SPKI pin) -> PASS
//!    - key rotation (new SPKI pin) -> old pin REJECTED, new pin PASS
//!    - cleartext HTTP on Home/AirCat routes -> 403 TLS_REQUIRED
//!    - HTTPS -> HTTP downgrade redirect -> REJECTED
//! 3. Multi-boot server restart & reconnection on persistent SQLite + identity:
//!    - Boot #1: enroll, approve, auth, live JSON Schema validation of all R1.5 responses against `vendor/michi-link/schemas/*.schema.json`
//!    - Boot #2: same `home_id` & `server_michi_id`, new `server_boot_id`, old token invalid, stale `server_boot_id` -> 409 `SERVER_BOOT_MISMATCH`, clean re-auth without re-enrollment
//!    - Boot #3: revocation persists across server restarts (`403 MEMBER_REVOKED`)

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;

use axum::extract::ConnectInfo;
use axum::http::StatusCode;
use axum::response::Redirect;
use axum::routing::get;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ed25519_dalek::SigningKey;
use michi_api::{
    create_router, validate_x509_for_home_tls, AirCatTlsInfo, AirCatTlsVerifiedConnection,
    AndroidTrustVerificationStatus, AppState, TlsCertificateProfile, TlsTrustMode,
};
use michi_config::Config;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, Error as RustlsError, RootCertStore, SignatureScheme};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use uuid::Uuid;

// ── Strict WebPKI + SPKI Pin Verifier (NO trust-all) ────────────────────────

#[derive(Debug)]
struct StrictWebPkiAndSpkiVerifier {
    webpki: Arc<WebPkiServerVerifier>,
    expected_spki_sha256: String,
}

impl StrictWebPkiAndSpkiVerifier {
    fn new(ca_pem: &[u8], expected_spki_sha256: String) -> Arc<Self> {
        let mut roots = RootCertStore::empty();
        let certs: Vec<CertificateDer<'static>> =
            rustls_pemfile::certs(&mut std::io::Cursor::new(ca_pem))
                .collect::<Result<Vec<_>, _>>()
                .unwrap();
        for c in certs {
            roots.add(c).unwrap();
        }
        let webpki = WebPkiServerVerifier::builder(Arc::new(roots))
            .build()
            .unwrap();
        Arc::new(Self {
            webpki,
            expected_spki_sha256,
        })
    }
}

/// Extract DER SubjectPublicKeyInfo from an X.509 certificate DER using `openssl x509 -pubkey`
/// so we independently compute SHA-256(SPKI DER) exactly like Android/OkHttp.
fn compute_spki_sha256_from_der(cert_der: &[u8]) -> Result<String, String> {
    let dir = std::env::temp_dir().join(format!("michi-spki-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let der_path = dir.join("leaf.der");
    std::fs::write(&der_path, cert_der).map_err(|e| e.to_string())?;

    let pub_out = Command::new("openssl")
        .args([
            "x509",
            "-inform",
            "DER",
            "-in",
            der_path.to_str().unwrap(),
            "-pubkey",
            "-noout",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    if !pub_out.status.success() {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(String::from_utf8_lossy(&pub_out.stderr).to_string());
    }
    let pub_pem_path = dir.join("pub.pem");
    std::fs::write(&pub_pem_path, &pub_out.stdout).map_err(|e| e.to_string())?;

    let der_out = Command::new("openssl")
        .args([
            "pkey",
            "-pubin",
            "-in",
            pub_pem_path.to_str().unwrap(),
            "-outform",
            "DER",
        ])
        .output()
        .map_err(|e| e.to_string())?;
    let _ = std::fs::remove_dir_all(&dir);
    if !der_out.status.success() {
        return Err(String::from_utf8_lossy(&der_out.stderr).to_string());
    }
    Ok(hex::encode(Sha256::digest(&der_out.stdout)))
}

impl ServerCertVerifier for StrictWebPkiAndSpkiVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        // 1. Standard strict CA chain + SAN hostname + validity check
        let verified = self.webpki.verify_server_cert(
            end_entity,
            intermediates,
            server_name,
            ocsp_response,
            now,
        )?;
        // 2. Strict SPKI SHA-256 pin check
        let actual_spki = compute_spki_sha256_from_der(end_entity.as_ref())
            .map_err(|e| RustlsError::General(format!("SPKI extraction failed: {e}")))?;
        if actual_spki != self.expected_spki_sha256 {
            return Err(RustlsError::General(format!(
                "SPKI pin mismatch: expected {}, got {}",
                self.expected_spki_sha256, actual_spki
            )));
        }
        Ok(verified)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        self.webpki.verify_tls12_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        self.webpki.verify_tls13_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.webpki.supported_verify_schemes()
    }
}

// ── OpenSSL Fixture Generator ───────────────────────────────────────────────

struct CertBundle {
    dir: PathBuf,
    ca_cert_pem: Vec<u8>,
    ca_key_path: PathBuf,
    ca_crt_path: PathBuf,
    fullchain_pem: Vec<u8>,
    leaf_key_pem: Vec<u8>,
    leaf_key_path: PathBuf,
    spki_sha256: String,
}

fn run_openssl(args: &[&str]) {
    let out = Command::new("openssl")
        .args(args)
        .output()
        .expect("openssl binary must be installed");
    assert!(
        out.status.success(),
        "openssl {:?} failed: {}",
        args,
        String::from_utf8_lossy(&out.stderr)
    );
}

fn generate_ca_and_leaf(prefix: &str, cn: &str, san: &str) -> CertBundle {
    let dir = std::env::temp_dir().join(format!("michi-r15-{prefix}-{}", Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();

    let ca_key = dir.join("ca.key");
    let ca_crt = dir.join("ca.crt");
    let leaf_key = dir.join("leaf.key");

    run_openssl(&[
        "req",
        "-x509",
        "-newkey",
        "ec",
        "-pkeyopt",
        "ec_paramgen_curve:prime256v1",
        "-nodes",
        "-keyout",
        ca_key.to_str().unwrap(),
        "-out",
        ca_crt.to_str().unwrap(),
        "-days",
        "30",
        "-subj",
        &format!("/CN=Michi R1.5 Test CA ({prefix})"),
        "-addext",
        "basicConstraints=critical,CA:TRUE",
        "-addext",
        "keyUsage=critical,keyCertSign,cRLSign",
    ]);

    run_openssl(&[
        "ecparam",
        "-name",
        "prime256v1",
        "-genkey",
        "-noout",
        "-out",
        leaf_key.to_str().unwrap(),
    ]);

    sign_leaf_with_ca(&dir, &ca_crt, &ca_key, &leaf_key, "leaf", cn, san)
}

fn sign_leaf_with_ca(
    dir: &Path,
    ca_crt: &Path,
    ca_key: &Path,
    leaf_key: &Path,
    tag: &str,
    cn: &str,
    san: &str,
) -> CertBundle {
    let leaf_csr = dir.join(format!("{tag}.csr"));
    let leaf_crt = dir.join(format!("{tag}.crt"));
    let ext_file = dir.join(format!("{tag}.ext"));

    run_openssl(&[
        "req",
        "-new",
        "-key",
        leaf_key.to_str().unwrap(),
        "-out",
        leaf_csr.to_str().unwrap(),
        "-subj",
        &format!("/CN={cn}"),
    ]);
    std::fs::write(
        &ext_file,
        format!(
            "basicConstraints=critical,CA:FALSE\nkeyUsage=critical,digitalSignature,keyEncipherment\nextendedKeyUsage=serverAuth\nsubjectAltName={san}\n"
        ),
    )
    .unwrap();
    run_openssl(&[
        "x509",
        "-req",
        "-in",
        leaf_csr.to_str().unwrap(),
        "-CA",
        ca_crt.to_str().unwrap(),
        "-CAkey",
        ca_key.to_str().unwrap(),
        "-CAcreateserial",
        "-out",
        leaf_crt.to_str().unwrap(),
        "-days",
        "30",
        "-extfile",
        ext_file.to_str().unwrap(),
    ]);

    let ca_cert_pem = std::fs::read(ca_crt).unwrap();
    let leaf_cert_pem = std::fs::read(&leaf_crt).unwrap();
    let leaf_key_pem = std::fs::read(leaf_key).unwrap();
    let mut fullchain_pem = leaf_cert_pem.clone();
    fullchain_pem.extend_from_slice(&ca_cert_pem);

    let leaf_der = rustls_pemfile::certs(&mut std::io::Cursor::new(&leaf_cert_pem))
        .next()
        .unwrap()
        .unwrap();
    let spki_sha256 = compute_spki_sha256_from_der(leaf_der.as_ref()).unwrap();

    CertBundle {
        dir: dir.to_path_buf(),
        ca_cert_pem,
        ca_key_path: ca_key.to_path_buf(),
        ca_crt_path: ca_crt.to_path_buf(),
        fullchain_pem,
        leaf_key_pem,
        leaf_key_path: leaf_key.to_path_buf(),
        spki_sha256,
    }
}

async fn spawn_tls_router(
    app: axum::Router,
    fullchain_pem: &[u8],
    leaf_key_pem: &[u8],
) -> (SocketAddr, tokio::task::JoinHandle<()>) {
    let certs: Vec<CertificateDer<'static>> =
        rustls_pemfile::certs(&mut std::io::Cursor::new(fullchain_pem))
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
    let key = rustls_pemfile::private_key(&mut std::io::Cursor::new(leaf_key_pem))
        .unwrap()
        .unwrap();
    let server_cfg = rustls::ServerConfig::builder()
        .with_no_client_auth()
        .with_single_cert(certs, key)
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server_cfg));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();

    let handle = tokio::spawn(async move {
        loop {
            let Ok((tcp, peer)) = listener.accept().await else {
                break;
            };
            let acceptor = acceptor.clone();
            let app = app.clone();
            tokio::spawn(async move {
                let Ok(tls_stream) = acceptor.accept(tcp).await else {
                    return;
                };
                let io = hyper_util::rt::TokioIo::new(tls_stream);
                let svc = hyper::service::service_fn(
                    move |req: hyper::Request<hyper::body::Incoming>| {
                        let mut axum_req = req.map(axum::body::Body::new);
                        axum_req.extensions_mut().insert(ConnectInfo(peer));
                        axum_req
                            .extensions_mut()
                            .insert(AirCatTlsVerifiedConnection);
                        let svc = app.clone();
                        async move { tower::ServiceExt::oneshot(svc, axum_req).await }
                    },
                );
                let _ = hyper_util::server::conn::auto::Builder::new(
                    hyper_util::rt::TokioExecutor::new(),
                )
                .serve_connection(io, svc)
                .await;
            });
        }
    });

    (addr, handle)
}

async fn strict_tls_get_health(
    addr: SocketAddr,
    sni: &str,
    ca_pem: &[u8],
    expected_spki_sha256: &str,
) -> Result<String, String> {
    let verifier = StrictWebPkiAndSpkiVerifier::new(ca_pem, expected_spki_sha256.to_string());
    let cfg = rustls::ClientConfig::builder()
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    let connector = tokio_rustls::TlsConnector::from(Arc::new(cfg));
    let tcp = tokio::net::TcpStream::connect(addr)
        .await
        .map_err(|e| format!("tcp connect failed: {e}"))?;
    let server_name = ServerName::try_from(sni.to_string()).unwrap();
    let mut stream = connector
        .connect(server_name, tcp)
        .await
        .map_err(|e| format!("tls handshake failed: {e}"))?;

    let req = format!(
        "GET /api/v1/server/info HTTP/1.1\r\nHost: {sni}:{}\r\nConnection: close\r\n\r\n",
        addr.port()
    );
    stream
        .write_all(req.as_bytes())
        .await
        .map_err(|e| format!("write failed: {e}"))?;
    let mut buf = Vec::new();
    stream
        .read_to_end(&mut buf)
        .await
        .map_err(|e| format!("read failed: {e}"))?;
    Ok(String::from_utf8_lossy(&buf).to_string())
}

// ── Schema Validator Helper ─────────────────────────────────────────────────

fn compile_michi_link_schema(filename: &str) -> jsonschema::Validator {
    let schema_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../vendor/michi-link/schemas")
        .canonicalize()
        .expect("vendor/michi-link/schemas must exist");
    let target_json: Value =
        serde_json::from_str(&std::fs::read_to_string(schema_dir.join(filename)).unwrap()).unwrap();

    let mut options = jsonschema::ValidationOptions::default();
    for entry in std::fs::read_dir(&schema_dir)
        .unwrap()
        .filter_map(|e| e.ok())
    {
        let path = entry.path();
        if path.extension().and_then(|s| s.to_str()) == Some("json") {
            let json: Value =
                serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
            if let Some(id) = json.get("$id").and_then(|v| v.as_str()).map(str::to_string) {
                if let Ok(resource) = jsonschema::Resource::from_contents(json) {
                    options.with_resource(id, resource);
                }
            }
        }
    }
    options.build(&target_json).unwrap()
}

fn assert_matches_schema(schema_file: &str, payload: &Value) {
    let validator = compile_michi_link_schema(schema_file);
    let errors: Vec<String> = validator
        .iter_errors(payload)
        .map(|e| format!("{}: {}", e.instance_path, e))
        .collect();
    assert!(
        errors.is_empty(),
        "Live server payload failed {schema_file} validation:\nErrors: {errors:#?}\nPayload: {payload:#}"
    );
}

// ── TEST 1: Real UDP Loopback Signed Discovery + IP/Port Change ─────────────

#[tokio::test]
async fn test_r15_10_real_udp_signed_discovery_and_ip_change_continuity() {
    let tmp = tempfile::tempdir().unwrap();
    let identity = Arc::new(
        michi_identity::IdentityManager::load_or_generate(tmp.path(), "R15 Discovery", "pwd")
            .unwrap(),
    );
    let home_root = michi_identity::HomeRootAuthority::generate();
    let connect = michi_connect::MichiConnect::new(identity.clone(), 9090, None);
    connect.set_home_id(home_root.home_id());

    let rx_sock = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let rx_addr = rx_sock.local_addr().unwrap();

    // Sender #1 announces initial IP/port over real UDP loopback
    let tx1 = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let announce_1 = connect
        .build_signed_announce(9090, "192.168.10.20")
        .unwrap();
    let bytes_1 = serde_json::to_vec(&announce_1).unwrap();
    tx1.send_to(&bytes_1, rx_addr).await.unwrap();

    let mut buf = [0u8; 8192];
    let (n1, _from1) = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        rx_sock.recv_from(&mut buf),
    )
    .await
    .unwrap()
    .unwrap();
    let recv_1: michi_identity::types::Announce = serde_json::from_slice(&buf[..n1]).unwrap();
    let verifier = michi_identity::DiscoveryEngine::new(identity.clone());
    let trust_1 = verifier.verify_announce(&recv_1, None).unwrap();
    assert_eq!(
        trust_1,
        michi_identity::types::TrustLevel::Verified(identity.michi_id().to_base64url())
    );
    assert_eq!(recv_1.host, "192.168.10.20");
    assert_eq!(recv_1.port, 9090);

    // Sender #2 announces AFTER DHCP IP + port change over real UDP loopback
    let tx2 = tokio::net::UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let announce_2 = connect
        .build_signed_announce(9191, "192.168.10.99")
        .unwrap();
    let bytes_2 = serde_json::to_vec(&announce_2).unwrap();
    tx2.send_to(&bytes_2, rx_addr).await.unwrap();

    let (n2, _from2) = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        rx_sock.recv_from(&mut buf),
    )
    .await
    .unwrap()
    .unwrap();
    let recv_2: michi_identity::types::Announce = serde_json::from_slice(&buf[..n2]).unwrap();
    let trust_2 = verifier.verify_announce(&recv_2, None).unwrap();
    assert_eq!(trust_2, trust_1, "michi_id MUST survive IP/port changes");
    assert_eq!(recv_2.michi_id, recv_1.michi_id);
    assert_eq!(recv_2.host, "192.168.10.99");
    assert_eq!(recv_2.port, 9191);

    // Tampered UDP payload MUST be rejected as TrustLevel::Invalid
    let mut tampered = recv_2.clone();
    tampered.port = 9999;
    assert_eq!(
        verifier.verify_announce(&tampered, None).unwrap(),
        michi_identity::types::TrustLevel::Invalid,
        "tampered UDP announce must return TrustLevel::Invalid"
    );
}

// ── TEST 2: Full Real TLS/SPKI Matrix + Cleartext & Downgrade Rejection ─────

#[tokio::test]
async fn test_r15_10_real_tls_spki_certification_matrix() {
    let _ = rustls::crypto::ring::default_provider().install_default();

    let tmp = tempfile::tempdir().unwrap();
    let music_dir = tmp.path().join("music");
    let config_dir = tmp.path().join("config");
    let cache_dir = tmp.path().join("cache");
    std::fs::create_dir_all(&music_dir).unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&cache_dir).unwrap();

    let db_url = format!("sqlite://{}", tmp.path().join("tls_matrix.db").display());
    let pool = michi_db::init_pool(&db_url).await.unwrap();
    let admin_id = Uuid::new_v4();
    let hash = michi_api::auth::hash_password("SuperSecretPass123!").unwrap();
    michi_db::create_user(&pool, &admin_id, "admin", &hash, true)
        .await
        .unwrap();

    let cfg = Config {
        port: 9090,
        music_paths: vec![music_dir],
        config_path: config_dir.clone(),
        cache_path: cache_dir,
        database_url: db_url,
        version: "1.0.0-rc.4",
        sync_peers: Vec::new(),
        sync_name: "michi-r15-tls".to_string(),
        listenbrainz_token: None,
        lastfm_token: None,
        scrobble_enabled: false,
        auth_username: Some("admin".to_string()),
        auth_password: Some("SuperSecretPass123!".to_string()),
        auth_enabled: true,
        allow_registration: false,
        server_id: Uuid::new_v4(),
        cors_origin: None,
        dev_mode: true,
        resource_profile: michi_core::ResourceProfile::Balanced,
        format_policy: michi_core::AudioFormatPolicy::LosslessOnly,
        stream_profile: michi_core::StreamProfile::Original,
        max_remote_bitrate: 320_000,
        remote_sync: false,
        language: "en".into(),
        ui: Default::default(),
        auto_backup_enabled: false,
        backup_max_keep: 7,
        job_max_concurrent: 3,
        reconnect_delay_max: 300,
        opensubsonic_enabled: false,
        trust_proxy: false,
        trusted_proxies: Vec::new(),
        deployment_platform: "docker".into(),
    };

    let identity = Arc::new(
        michi_identity::IdentityManager::load_or_generate(&config_dir, "R15 TLS", "pwd").unwrap(),
    );
    let state = AppState::new_with_identity(cfg, pool, Some(admin_id), identity);
    // Mark TLS listener ready so cleartext HTTP requests on Home/AirCat endpoints fail-closed with 403 TLS_REQUIRED
    *state.aircat_tls.write().await = Some(AirCatTlsInfo {
        pinned_base_url: "https://localhost:9443".to_string(),
        tls_spki_sha256: "a".repeat(64),
        cert_path: config_dir.join("leaf.crt"),
        key_path: config_dir.join("leaf.key"),
        tls_port: 9443,
        tls_trust_mode: TlsTrustMode::CaChained,
        certificate_profile: TlsCertificateProfile::CaIssuedChainPresent,
        chain_cryptographically_verified: true,
        android_trust_verification_status: AndroidTrustVerificationStatus::NotVerified,
        cert_chain_len: 2,
        cert_not_before: None,
        cert_not_after: None,
    });
    state.set_aircat_tls_listener_ready(true);
    let app = create_router(state.clone());

    // Generate fixtures:
    // 1) Primary valid CA + localhost leaf
    let valid_fx = generate_ca_and_leaf("valid", "localhost", "DNS:localhost,IP:127.0.0.1");
    // 2) Untrusted CA
    let untrusted_fx = generate_ca_and_leaf("untrusted", "localhost", "DNS:localhost,IP:127.0.0.1");
    // 3) Wrong SAN leaf signed by the VALID CA
    let wrong_san_fx = sign_leaf_with_ca(
        &valid_fx.dir,
        &valid_fx.ca_crt_path,
        &valid_fx.ca_key_path,
        &valid_fx.leaf_key_path,
        "wrong_san",
        "wrong.local",
        "DNS:wrong.local",
    );
    // 4) Renewed cert with SAME private key (SPKI pin MUST stay identical!)
    let renewed_same_key_fx = sign_leaf_with_ca(
        &valid_fx.dir,
        &valid_fx.ca_crt_path,
        &valid_fx.ca_key_path,
        &valid_fx.leaf_key_path,
        "renewed_same_key",
        "localhost",
        "DNS:localhost,IP:127.0.0.1",
    );
    assert_eq!(
        renewed_same_key_fx.spki_sha256, valid_fx.spki_sha256,
        "renewing a cert with the same key MUST preserve SPKI SHA-256"
    );
    // 5) Rotated key cert signed by SAME valid CA (new SPKI pin!)
    let rotated_key_path = valid_fx.dir.join("rotated.key");
    run_openssl(&[
        "ecparam",
        "-name",
        "prime256v1",
        "-genkey",
        "-noout",
        "-out",
        rotated_key_path.to_str().unwrap(),
    ]);
    let rotated_key_fx = sign_leaf_with_ca(
        &valid_fx.dir,
        &valid_fx.ca_crt_path,
        &valid_fx.ca_key_path,
        &rotated_key_path,
        "rotated_key",
        "localhost",
        "DNS:localhost,IP:127.0.0.1",
    );
    assert_ne!(
        rotated_key_fx.spki_sha256, valid_fx.spki_sha256,
        "key rotation MUST change SPKI SHA-256"
    );

    // Case 1 & 2 & 3: Valid server listener
    let (addr_valid, h_valid) =
        spawn_tls_router(app.clone(), &valid_fx.fullchain_pem, &valid_fx.leaf_key_pem).await;

    // 1) Valid CA + matching SAN + matching SPKI pin -> PASS
    let ok_resp = strict_tls_get_health(
        addr_valid,
        "localhost",
        &valid_fx.ca_cert_pem,
        &valid_fx.spki_sha256,
    )
    .await
    .expect("Case 1 (valid CA + SAN + SPKI pin) MUST succeed");
    assert!(ok_resp.starts_with("HTTP/1.1 200 OK"));

    // 2) Valid CA + matching SAN + WRONG SPKI pin -> REJECTED
    let wrong_pin_res = strict_tls_get_health(
        addr_valid,
        "localhost",
        &valid_fx.ca_cert_pem,
        &"0".repeat(64),
    )
    .await;
    assert!(
        wrong_pin_res.is_err(),
        "Case 2 (wrong SPKI pin) MUST be rejected"
    );

    // 3) Untrusted CA -> REJECTED
    let untrusted_res = strict_tls_get_health(
        addr_valid,
        "localhost",
        &untrusted_fx.ca_cert_pem,
        &valid_fx.spki_sha256,
    )
    .await;
    assert!(
        untrusted_res.is_err(),
        "Case 3 (untrusted CA) MUST be rejected"
    );
    h_valid.abort();

    // 4) Wrong hostname SAN -> REJECTED even with trusted CA + matching SPKI pin
    let (addr_wrong_san, h_san) = spawn_tls_router(
        app.clone(),
        &wrong_san_fx.fullchain_pem,
        &wrong_san_fx.leaf_key_pem,
    )
    .await;
    let san_res = strict_tls_get_health(
        addr_wrong_san,
        "localhost",
        &valid_fx.ca_cert_pem,
        &wrong_san_fx.spki_sha256,
    )
    .await;
    assert!(
        san_res.is_err(),
        "Case 4 (wrong SAN wrong.local vs localhost) MUST be rejected"
    );
    h_san.abort();

    // 5) Cert renewal with SAME key -> PASS with original SPKI pin
    let (addr_renewed, h_ren) = spawn_tls_router(
        app.clone(),
        &renewed_same_key_fx.fullchain_pem,
        &renewed_same_key_fx.leaf_key_pem,
    )
    .await;
    let ren_resp = strict_tls_get_health(
        addr_renewed,
        "localhost",
        &valid_fx.ca_cert_pem,
        &valid_fx.spki_sha256,
    )
    .await
    .expect("Case 5 (cert renewal with same key) MUST pass with existing SPKI pin");
    assert!(ren_resp.starts_with("HTTP/1.1 200 OK"));
    h_ren.abort();

    // 6) Key rotation -> old pin REJECTED, new pin PASS
    let (addr_rotated, h_rot) = spawn_tls_router(
        app.clone(),
        &rotated_key_fx.fullchain_pem,
        &rotated_key_fx.leaf_key_pem,
    )
    .await;
    assert!(
        strict_tls_get_health(
            addr_rotated,
            "localhost",
            &valid_fx.ca_cert_pem,
            &valid_fx.spki_sha256,
        )
        .await
        .is_err(),
        "Case 6a (key rotation with stale pin) MUST be rejected"
    );
    let rot_ok = strict_tls_get_health(
        addr_rotated,
        "localhost",
        &valid_fx.ca_cert_pem,
        &rotated_key_fx.spki_sha256,
    )
    .await
    .expect("Case 6b (key rotation with updated pin) MUST succeed");
    assert!(rot_ok.starts_with("HTTP/1.1 200 OK"));
    h_rot.abort();

    // 7) Cleartext HTTP on Home/AirCat route -> 403 TLS_REQUIRED
    let http_listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let http_addr = http_listener.local_addr().unwrap();
    let http_app = app.clone();
    let h_http = tokio::spawn(async move {
        let _ = axum::serve(
            http_listener,
            http_app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await;
    });
    let http_client = reqwest::Client::new();
    let clear_resp = http_client
        .post(format!(
            "http://127.0.0.1:{}/api/v1/home/enrollment/challenge",
            http_addr.port()
        ))
        .json(&json!({
            "purpose": "home_enrollment",
            "home_id": state.home_root_authority.home_id(),
            "client_michi_id": "rz2gnw8LRcZPMln7OHAknoEL5Dg8TFyJ7utfFKJyPlE",
            "client_public_key": "F8t5-ytBIPKx7GXkGY1uCLKOgT_rAeSkAIObheGAgM4"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(clear_resp.status(), StatusCode::FORBIDDEN);
    let clear_json: Value = clear_resp.json().await.unwrap();
    assert_eq!(clear_json["error"]["code"], "TLS_REQUIRED");
    h_http.abort();

    // 8) HTTPS -> HTTP insecure downgrade redirect MUST be rejected by strict client policy
    let downgrade_target = format!("http://127.0.0.1:{}/api/v1/server/info", http_addr.port());
    let redirect_app = axum::Router::new().route(
        "/downgrade",
        get(move || {
            let url = downgrade_target.clone();
            async move { Redirect::temporary(&url) }
        }),
    );
    let (addr_redir, h_redir) = spawn_tls_router(
        redirect_app,
        &valid_fx.fullchain_pem,
        &valid_fx.leaf_key_pem,
    )
    .await;
    let trusted_ca = reqwest::Certificate::from_pem(&valid_fx.ca_cert_pem).unwrap();
    let strict_redirect_client = reqwest::Client::builder()
        .add_root_certificate(trusted_ca)
        .resolve("localhost", addr_redir)
        .redirect(reqwest::redirect::Policy::custom(|attempt| {
            if attempt.url().scheme() != "https" {
                attempt.error("insecure HTTPS->HTTP downgrade redirect rejected")
            } else {
                attempt.follow()
            }
        }))
        .build()
        .unwrap();
    let redir_res = strict_redirect_client
        .get(format!("https://localhost:{}/downgrade", addr_redir.port()))
        .send()
        .await;
    assert!(
        redir_res.is_err(),
        "Case 8 (HTTPS->HTTP downgrade redirect) MUST be rejected"
    );
    h_redir.abort();

    let _ = std::fs::remove_dir_all(&valid_fx.dir);
    let _ = std::fs::remove_dir_all(&untrusted_fx.dir);
}

// ── TEST 3: Multi-Boot Server Restart, Reconnection, Persistent Revocation & Live JSON Schema Gate ─

async fn boot_persistent_server(
    root_dir: &Path,
    fx: &CertBundle,
    server_id: Uuid,
) -> (
    SocketAddr,
    AppState,
    tokio::task::JoinHandle<()>,
    reqwest::Client,
) {
    let music_dir = root_dir.join("music");
    let config_dir = root_dir.join("config");
    let cache_dir = root_dir.join("cache");
    std::fs::create_dir_all(&music_dir).unwrap();
    std::fs::create_dir_all(&config_dir).unwrap();
    std::fs::create_dir_all(&cache_dir).unwrap();

    let db_url = format!("sqlite://{}", root_dir.join("persistent.db").display());
    let pool = michi_db::init_pool(&db_url).await.unwrap();
    let admin_id = match michi_db::get_user_by_username(&pool, "admin")
        .await
        .unwrap()
    {
        Some((id, _, _, _)) => id,
        None => {
            let id = Uuid::new_v4();
            let hash = michi_api::auth::hash_password("SuperSecretPass123!").unwrap();
            michi_db::create_user(&pool, &id, "admin", &hash, true)
                .await
                .unwrap();
            id
        }
    };

    let cfg = Config {
        port: 9090,
        music_paths: vec![music_dir],
        config_path: config_dir.clone(),
        cache_path: cache_dir,
        database_url: db_url,
        version: "1.0.0-rc.4",
        sync_peers: Vec::new(),
        sync_name: "michi-r15-multiboot".to_string(),
        listenbrainz_token: None,
        lastfm_token: None,
        scrobble_enabled: false,
        auth_username: Some("admin".to_string()),
        auth_password: Some("SuperSecretPass123!".to_string()),
        auth_enabled: true,
        allow_registration: false,
        server_id,
        cors_origin: None,
        dev_mode: true,
        resource_profile: michi_core::ResourceProfile::Balanced,
        format_policy: michi_core::AudioFormatPolicy::LosslessOnly,
        stream_profile: michi_core::StreamProfile::Original,
        max_remote_bitrate: 320_000,
        remote_sync: false,
        language: "en".into(),
        ui: Default::default(),
        auto_backup_enabled: false,
        backup_max_keep: 7,
        job_max_concurrent: 3,
        reconnect_delay_max: 300,
        opensubsonic_enabled: false,
        trust_proxy: false,
        trusted_proxies: Vec::new(),
        deployment_platform: "docker".into(),
    };

    let identity = Arc::new(
        michi_identity::IdentityManager::load_or_generate(&config_dir, "R15 MultiBoot", "pwd")
            .unwrap(),
    );
    let state = AppState::new_with_identity(cfg, pool, Some(admin_id), identity);
    let app = create_router(state.clone());
    let (addr, handle) = spawn_tls_router(app, &fx.fullchain_pem, &fx.leaf_key_pem).await;
    let base_https = format!("https://localhost:{}", addr.port());

    let verified = validate_x509_for_home_tls(
        &fx.fullchain_pem,
        &fx.leaf_key_pem,
        &base_https,
        chrono::Utc::now(),
    )
    .unwrap();
    *state.aircat_tls.write().await = Some(AirCatTlsInfo {
        pinned_base_url: base_https,
        tls_spki_sha256: verified.tls_spki_sha256,
        cert_path: fx.dir.join("leaf.crt"),
        key_path: fx.dir.join("leaf.key"),
        tls_port: addr.port(),
        tls_trust_mode: TlsTrustMode::CaChained,
        certificate_profile: TlsCertificateProfile::CaIssuedChainPresent,
        chain_cryptographically_verified: true,
        android_trust_verification_status: AndroidTrustVerificationStatus::NotVerified,
        cert_chain_len: 2,
        cert_not_before: Some(verified.not_before.to_rfc3339()),
        cert_not_after: Some(verified.not_after.to_rfc3339()),
    });
    state.set_aircat_tls_listener_ready(true);

    let ca = reqwest::Certificate::from_pem(&fx.ca_cert_pem).unwrap();
    let client = reqwest::Client::builder()
        .add_root_certificate(ca)
        .resolve("localhost", addr)
        .build()
        .unwrap();

    (addr, state, handle, client)
}

#[tokio::test]
async fn test_r15_10_multiboot_reconnection_revocation_and_live_schema_validation() {
    let _ = rustls::crypto::ring::default_provider().install_default();

    let fx = generate_ca_and_leaf("multiboot", "localhost", "DNS:localhost,IP:127.0.0.1");
    let root_tmp = tempfile::tempdir().unwrap();
    let stable_server_id = Uuid::new_v4();

    // Persistent mobile client keypair
    let client_sk = SigningKey::generate(&mut rand::rngs::OsRng);
    let client_pk = URL_SAFE_NO_PAD.encode(client_sk.verifying_key().to_bytes());
    let client_mid =
        michi_identity::MichiId::from_public_key(&client_sk.verifying_key()).to_base64url();

    // ── BOOT #1 ──────────────────────────────────────────────────────────────
    let (addr1, state1, handle1, http1) =
        boot_persistent_server(root_tmp.path(), &fx, stable_server_id).await;
    let base1 = format!("https://localhost:{}", addr1.port());

    // Admin login over real HTTPS (no AppState shortcuts!)
    let login1: Value = http1
        .post(format!("{base1}/api/auth/login"))
        .json(&json!({ "username": "admin", "password": "SuperSecretPass123!" }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let admin_tok1 = login1["token"].as_str().unwrap().to_string();

    // GET /api/v1/server/info -> validate against vendor/michi-link/schemas/server-info.schema.json
    let info1: Value = http1
        .get(format!("{base1}/api/v1/server/info"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_matches_schema("server-info.schema.json", &info1);
    let home_id = info1["michi_home_id"].as_str().unwrap().to_string();
    let server_mid = info1["michi_id"].as_str().unwrap().to_string();
    let boot_id_1 = info1["server_boot_id"].as_str().unwrap().to_string();

    // Seed a real audio track on disk + SQLite
    let music_dir = root_tmp.path().join("music");
    let wav_path = music_dir.join("boot_track.wav");
    let mut wav = vec![0u8; 44 + 1920];
    wav[0..4].copy_from_slice(b"RIFF");
    wav[4..8].copy_from_slice(&(36u32 + 1920).to_le_bytes());
    wav[8..16].copy_from_slice(b"WAVEfmt ");
    wav[16..20].copy_from_slice(&16u32.to_le_bytes());
    wav[20..22].copy_from_slice(&1u16.to_le_bytes());
    wav[22..24].copy_from_slice(&2u16.to_le_bytes());
    wav[24..28].copy_from_slice(&48000u32.to_le_bytes());
    wav[28..32].copy_from_slice(&(48000u32 * 4).to_le_bytes());
    wav[32..34].copy_from_slice(&4u16.to_le_bytes());
    wav[34..36].copy_from_slice(&16u16.to_le_bytes());
    wav[36..40].copy_from_slice(b"data");
    wav[40..44].copy_from_slice(&1920u32.to_le_bytes());
    std::fs::write(&wav_path, &wav).unwrap();
    let track = michi_core::Track {
        id: michi_core::track_id_from_library_path(&music_dir, &wav_path),
        title: Some("MultiBoot Song".to_string()),
        artist: Some("Michi".to_string()),
        album: Some("R1.5".to_string()),
        album_artist: Some("Michi".to_string()),
        duration_ms: Some(10_000),
        file_path: wav_path.to_string_lossy().to_string(),
        format: michi_core::AudioFormat::Wav,
        sample_rate: Some(48000),
        bit_depth: Some(16),
        channels: Some(2),
        artwork_id: None,
        genre: None,
        year: Some(2026),
        track_number: Some(1),
        disc_number: Some(1),
        content_hash: None,
        file_size: Some(wav.len() as u64),
        file_mtime_ns: None,
        starred: false,
        rating: 0,
        starred_at: None,
        replaygain_track_gain: None,
        replaygain_track_peak: None,
        created_at: chrono::Utc::now(),
        updated_at: chrono::Utc::now(),
    };
    michi_db::upsert_track(&state1.db, &track).await.unwrap();

    // Enroll mobile client + approve
    let ch1: Value = http1
        .post(format!("{base1}/api/v1/home/enrollment/challenge"))
        .json(&json!({
            "purpose": "home_enrollment",
            "home_id": home_id,
            "client_michi_id": client_mid,
            "client_public_key": client_pk,
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let pop_sig = michi_identity::sign_home_enrollment_pop(
        &client_sk,
        &home_id,
        &server_mid,
        &client_mid,
        &client_pk,
        ch1["challenge_id"].as_str().unwrap(),
        ch1["challenge_nonce"].as_str().unwrap(),
    );
    let enr1: Value = http1
        .post(format!("{base1}/api/v1/home/enrollment/request"))
        .json(&json!({
            "home_id": home_id,
            "client_michi_id": client_mid,
            "client_public_key": client_pk,
            "device_name": "Pixel MultiBoot",
            "device_type": "mobile",
            "requested_roles": ["mobile_player", "remote_controller"],
            "challenge_id": ch1["challenge_id"],
            "client_signature": pop_sig,
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let req_id = enr1["request_id"].as_str().unwrap().to_string();

    let appr: Value = http1
        .post(format!("{base1}/api/v1/home/enrollment/{req_id}/approve"))
        .bearer_auth(&admin_tok1)
        .json(&json!({
            "approved_roles": ["mobile_player", "remote_controller"]
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let membership = appr["membership"].clone();
    assert_matches_schema("michi-membership.schema.json", &membership);

    // Authenticate on Boot #1
    let auth_ch1: Value = http1
        .post(format!("{base1}/api/v1/auth/challenge"))
        .json(&json!({
            "home_id": home_id,
            "client_michi_id": client_mid,
            "client_public_key": client_pk,
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let auth_sig1 = michi_identity::sign_device_auth_challenge(
        &client_sk,
        &home_id,
        &server_mid,
        &client_mid,
        auth_ch1["challenge_id"].as_str().unwrap(),
        auth_ch1["challenge_nonce"].as_str().unwrap(),
    );
    let sess1: Value = http1
        .post(format!("{base1}/api/v1/auth/session"))
        .json(&json!({
            "challenge_id": auth_ch1["challenge_id"],
            "client_michi_id": client_mid,
            "client_signature": auth_sig1,
            "membership": membership,
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let token_1 = sess1["session_token"].as_str().unwrap().to_string();

    // R4-A01 / R4-T002: Fresh Home membership starts conservative (queue.write denied until explicit admin grant)
    let pre_grant_resp = http1
        .post(format!("{base1}/api/v1/queue/items"))
        .bearer_auth(&token_1)
        .header("X-Michi-Device-Id", &client_mid)
        .json(&json!({ "track_ids": [track.id], "position": "end" }))
        .send()
        .await
        .unwrap();
    assert_eq!(pre_grant_resp.status(), reqwest::StatusCode::FORBIDDEN);

    http1
        .put(format!(
            "{base1}/api/v1/admin/access/grants/home:{client_mid}"
        ))
        .bearer_auth(&admin_tok1)
        .json(&json!({
            "scopes": [
                "hub.read",
                "catalog.read",
                "stream.read",
                "playback.read",
                "playback.control",
                "queue.write",
                "aircat.pull"
            ],
            "note": "R4-A01 explicit grant for multi-boot schema certification"
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();

    // Live JSON Schema validation of R1.5 endpoints over real HTTPS!
    let _ = http1
        .post(format!("{base1}/api/v1/queue/items"))
        .bearer_auth(&token_1)
        .header("X-Michi-Device-Id", &client_mid)
        .json(&json!({ "track_ids": [track.id], "position": "end" }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();

    let live_queue: Value = http1
        .get(format!("{base1}/api/v1/queue"))
        .bearer_auth(&token_1)
        .header("X-Michi-Device-Id", &client_mid)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_matches_schema("queue.schema.json", &live_queue);

    let live_pb: Value = http1
        .get(format!("{base1}/api/v1/playback/state"))
        .bearer_auth(&token_1)
        .header("X-Michi-Device-Id", &client_mid)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_matches_schema("playback-state.schema.json", &live_pb);

    let live_repeat: Value = http1
        .post(format!("{base1}/api/v1/queue/repeat"))
        .bearer_auth(&token_1)
        .header("X-Michi-Device-Id", &client_mid)
        .json(&json!({ "mode": "all" }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_matches_schema("queue-repeat-response.schema.json", &live_repeat);

    let live_shuffle: Value = http1
        .post(format!("{base1}/api/v1/queue/shuffle"))
        .bearer_auth(&token_1)
        .header("X-Michi-Device-Id", &client_mid)
        .json(&json!({ "enabled": true }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_matches_schema("queue-shuffle-response.schema.json", &live_shuffle);

    let live_roster: Value = http1
        .get(format!("{base1}/api/v1/home/roster"))
        .bearer_auth(&admin_tok1)
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_matches_schema("home-device-roster.schema.json", &live_roster);

    // Shut down Boot #1 completely
    handle1.abort();
    drop(state1);

    // ── BOOT #2 (Same persistent DB + identity) ──────────────────────────────
    let (addr2, state2, handle2, http2) =
        boot_persistent_server(root_tmp.path(), &fx, stable_server_id).await;
    let base2 = format!("https://localhost:{}", addr2.port());

    let info2: Value = http2
        .get(format!("{base2}/api/v1/server/info"))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_matches_schema("server-info.schema.json", &info2);
    assert_eq!(info2["michi_home_id"], home_id);
    assert_eq!(info2["michi_id"], server_mid);
    let boot_id_2 = info2["server_boot_id"].as_str().unwrap().to_string();
    assert_ne!(
        boot_id_2, boot_id_1,
        "server_boot_id MUST change across server restarts"
    );

    // Old ephemeral session token from Boot #1 MUST be rejected
    let stale_tok_resp = http2
        .get(format!("{base2}/api/v1/queue"))
        .bearer_auth(&token_1)
        .header("X-Michi-Device-Id", &client_mid)
        .send()
        .await
        .unwrap();
    assert_eq!(stale_tok_resp.status(), StatusCode::UNAUTHORIZED);

    // Re-authenticate cleanly using persisted membership (NO re-enrollment!)
    let auth_ch2: Value = http2
        .post(format!("{base2}/api/v1/auth/challenge"))
        .json(&json!({
            "home_id": home_id,
            "client_michi_id": client_mid,
            "client_public_key": client_pk,
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let auth_sig2 = michi_identity::sign_device_auth_challenge(
        &client_sk,
        &home_id,
        &server_mid,
        &client_mid,
        auth_ch2["challenge_id"].as_str().unwrap(),
        auth_ch2["challenge_nonce"].as_str().unwrap(),
    );
    let sess2: Value = http2
        .post(format!("{base2}/api/v1/auth/session"))
        .json(&json!({
            "challenge_id": auth_ch2["challenge_id"],
            "client_michi_id": client_mid,
            "client_signature": auth_sig2,
            "membership": membership,
        }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let token_2 = sess2["session_token"].as_str().unwrap().to_string();

    // Stale boot_id_1 precondition on Boot #2 MUST return 409 SERVER_BOOT_MISMATCH conforming to error.schema.json
    let stale_boot_resp = http2
        .post(format!("{base2}/api/v1/queue/items"))
        .bearer_auth(&token_2)
        .header("X-Michi-Device-Id", &client_mid)
        .json(&json!({
            "track_ids": [track.id],
            "position": "end",
            "server_boot_id": boot_id_1,
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(stale_boot_resp.status(), StatusCode::CONFLICT);
    let stale_boot_err: Value = stale_boot_resp.json().await.unwrap();
    assert_matches_schema("error.schema.json", &stale_boot_err);
    assert_eq!(stale_boot_err["error"]["code"], "SERVER_BOOT_MISMATCH");

    // Current boot_id_2 succeeds!
    let ok_boot2 = http2
        .post(format!("{base2}/api/v1/queue/items"))
        .bearer_auth(&token_2)
        .header("X-Michi-Device-Id", &client_mid)
        .json(&json!({
            "track_ids": [track.id],
            "position": "end",
            "server_boot_id": boot_id_2,
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok_boot2.status(), StatusCode::OK);

    // Revoke client on Boot #2
    let login2: Value = http2
        .post(format!("{base2}/api/auth/login"))
        .json(&json!({ "username": "admin", "password": "SuperSecretPass123!" }))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json()
        .await
        .unwrap();
    let admin_tok2 = login2["token"].as_str().unwrap().to_string();
    let rev_resp = http2
        .post(format!("{base2}/api/v1/home/revoke"))
        .bearer_auth(&admin_tok2)
        .json(&json!({
            "device_michi_id": client_mid,
            "reason": "lost_device_r15_test"
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(rev_resp.status(), StatusCode::OK);

    // Shut down Boot #2
    handle2.abort();
    drop(state2);

    // ── BOOT #3 (Verify revocation persisted across restart!) ────────────────
    let (addr3, state3, handle3, http3) =
        boot_persistent_server(root_tmp.path(), &fx, stable_server_id).await;
    let base3 = format!("https://localhost:{}", addr3.port());

    let revoked_ch = http3
        .post(format!("{base3}/api/v1/auth/challenge"))
        .json(&json!({
            "home_id": home_id,
            "client_michi_id": client_mid,
            "client_public_key": client_pk,
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(revoked_ch.status(), StatusCode::FORBIDDEN);
    let revoked_err: Value = revoked_ch.json().await.unwrap();
    assert_matches_schema("error.schema.json", &revoked_err);
    assert_eq!(revoked_err["error"]["code"], "MEMBER_REVOKED");

    handle3.abort();
    drop(state3);
    let _ = std::fs::remove_dir_all(&fx.dir);
}
