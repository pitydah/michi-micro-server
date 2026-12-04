//! Outbound legacy server-sync transport. No change to inbound authorization.
//! Secrets are provisioned out of band, never through Settings or peer URLs.
use std::{collections::HashSet, fs::File, io::Read, path::Path, sync::Arc};
use tokio_tungstenite::{
    tungstenite::{
        client::IntoClientRequest,
        http::{header::AUTHORIZATION, HeaderValue, Request},
    },
    Connector,
};

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct PeerCredential {
    endpoint: String,
    session_token: String,
}

pub(crate) struct PeerTransport {
    endpoint: String,
    authorization: Option<HeaderValue>,
    tls: Option<Arc<rustls::ClientConfig>>,
}

fn bounded_file(path: &Path, limit: u64, secret: bool) -> Result<Vec<u8>, &'static str> {
    let file = File::open(path).map_err(|_| "cannot open configured peer file")?;
    let metadata = file.metadata().map_err(|_| "cannot inspect peer file")?;
    if !metadata.is_file() || metadata.len() > limit {
        return Err("invalid peer file");
    }
    #[cfg(unix)]
    if secret {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o077 != 0 {
            return Err("peer credential file must be private");
        }
    }
    #[cfg(not(unix))]
    let _ = secret;
    let mut bytes = Vec::new();
    file.take(limit + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "cannot read peer file")?;
    if bytes.len() as u64 > limit {
        return Err("peer file too large");
    }
    Ok(bytes)
}

fn authorization_for(endpoint: &str, bytes: &[u8]) -> Result<Option<HeaderValue>, &'static str> {
    let entries: Vec<PeerCredential> =
        serde_json::from_slice(bytes).map_err(|_| "invalid peer credential file")?;
    let mut seen = HashSet::new();
    let mut authorization = None;
    for entry in entries {
        if !entry.endpoint.starts_with("wss://")
            || crate::sync_peer_endpoint(&entry.endpoint).as_deref()
                != Some(entry.endpoint.as_str())
            || !seen.insert(entry.endpoint.clone())
        {
            return Err("credential endpoint must be a unique canonical WSS endpoint");
        }
        let token = &entry.session_token;
        if token.is_empty()
            || token.len() > 4096
            || !token
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-._~+/=".contains(&b))
        {
            return Err("invalid peer session token");
        }
        if entry.endpoint == endpoint {
            let mut value = HeaderValue::from_str(&format!("Bearer {token}"))
                .map_err(|_| "invalid peer authorization")?;
            value.set_sensitive(true);
            authorization = Some(value);
        }
    }
    Ok(authorization)
}

// Reuse the R1.7.3.2 trust policy (WebPKI + the provisioned private CA).
// An explicit WebUI peer CA is an optional override of the existing CA path.
fn tls_config(ca: Option<&Path>) -> Result<Arc<rustls::ClientConfig>, &'static str> {
    match crate::build_outbound_ws_tls_connector(ca)
        .map_err(|_| "invalid peer TLS configuration")?
    {
        Connector::Rustls(config) => Ok(config),
        _ => Err("peer TLS connector must verify certificates"),
    }
}

impl PeerTransport {
    pub(crate) fn from_environment(endpoint: &str) -> Result<Self, &'static str> {
        let secure = endpoint.starts_with("wss://");
        if crate::sync_peer_endpoint(endpoint).as_deref() != Some(endpoint) {
            return Err("invalid canonical peer endpoint");
        }
        let authorization = match std::env::var_os("MICHI_SYNC_PEER_AUTH_FILE") {
            Some(path) => {
                authorization_for(endpoint, &bounded_file(Path::new(&path), 65536, true)?)?
            }
            None => None,
        };
        if authorization.is_some() && !secure {
            return Err("peer credentials require WSS");
        }
        let ca = std::env::var_os("MICHI_SYNC_PEER_CA_FILE");
        let tls = if secure {
            Some(tls_config(ca.as_deref().map(Path::new))?)
        } else {
            None
        };
        Ok(Self {
            endpoint: endpoint.to_owned(),
            authorization,
            tls,
        })
    }
    pub(crate) fn request(&self, endpoint: &str) -> Result<Request<()>, &'static str> {
        if endpoint != self.endpoint {
            return Err("peer endpoint changed");
        }
        let mut request = endpoint
            .into_client_request()
            .map_err(|_| "invalid WebSocket request")?;
        if let Some(value) = &self.authorization {
            if !endpoint.starts_with("wss://") || self.tls.is_none() {
                return Err("peer credentials require verified TLS");
            }
            request.headers_mut().insert(AUTHORIZATION, value.clone());
        }
        Ok(request)
    }
    pub(crate) fn connector(&self) -> Option<Connector> {
        self.tls
            .as_ref()
            .map(|config| Connector::Rustls(config.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const PEER: &str = "wss://peer.local/api/sync";
    const FIXTURE: &[u8] =
        br#"[{"endpoint":"wss://peer.local/api/sync","session_token":"fixture-token"}]"#;
    #[test]
    fn credentials_are_origin_bound_and_sensitive() {
        let auth = authorization_for(PEER, FIXTURE).unwrap().unwrap();
        assert!(auth.is_sensitive());
        assert_eq!(auth.to_str().unwrap(), "Bearer fixture-token");
        for endpoint in [
            "ws://peer.local/api/sync",
            "wss://other.local/api/sync",
            "wss://peer.local:9443/api/sync",
        ] {
            assert!(authorization_for(endpoint, FIXTURE).unwrap().is_none());
        }
    }
    #[test]
    fn rejects_insecure_duplicate_or_malformed_credentials() {
        for json in [
            r#"[{"endpoint":"ws://peer.local/api/sync","session_token":"x"}]"#,
            r#"[{"endpoint":"wss://peer.local","session_token":"x"}]"#,
            r#"[{"endpoint":"wss://peer.local/api/sync","session_token":"x"},{"endpoint":"wss://peer.local/api/sync","session_token":"y"}]"#,
            r#"[{"endpoint":"wss://peer.local/api/sync","session_token":"x\r\ny"}]"#,
        ] {
            assert!(authorization_for(PEER, json.as_bytes()).is_err());
        }
    }
    #[test]
    fn request_cannot_forward_credentials_or_use_plaintext() {
        let auth = authorization_for(PEER, FIXTURE).unwrap();
        let transport = PeerTransport {
            endpoint: PEER.to_owned(),
            authorization: auth,
            tls: None,
        };
        assert!(transport.request(PEER).is_err());
        assert!(transport.request("wss://other.local/api/sync").is_err());
        let plain = PeerTransport {
            endpoint: "ws://peer.local/api/sync".into(),
            authorization: None,
            tls: None,
        };
        assert!(!plain
            .request(&plain.endpoint)
            .unwrap()
            .headers()
            .contains_key(AUTHORIZATION));
    }
    #[test]
    fn invalid_explicit_ca_fails_closed() {
        let temp = tempfile::NamedTempFile::new().unwrap();
        assert!(tls_config(Some(temp.path())).is_err());
    }

    // Public, generated test-only CA/certificates and key; never use for deployment.
    // Valid 2020-2040, SAN 127.0.0.1 or deliberately wrong 127.0.0.2.
    const CA_PEM: &str = r#"-----BEGIN CERTIFICATE-----
MIIBYzCCAQqgAwIBAgIUNEfovgGI+m9uQs2/uBF9zoAhBQkwCgYIKoZIzj0EAwIw
HjEcMBoGA1UEAwwTTWljaGkgV2ViVUkgdGVzdCBDQTAeFw0yMDAxMDEwMDAwMDBa
Fw00MDAxMDEwMDAwMDBaMB4xHDAaBgNVBAMME01pY2hpIFdlYlVJIHRlc3QgQ0Ew
WTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAASanr9v1rfflo3CvZrEc6nXChuxqTgm
Bkl0kVwF4TLLFiolMscM2z0brSL9vVgPJdnTSoPQuMfG7c1DmNVtJ/2yoyYwJDAS
BgNVHRMBAf8ECDAGAQH/AgEAMA4GA1UdDwEB/wQEAwIBhjAKBggqhkjOPQQDAgNH
ADBEAiBBqXO19fdkYe7eEAxdYVmNGcNFizG7p76DRMlsYpmNBAIgIiylSZeZxmdi
2uFKp77IyyMufToobIOh5AFbkhUSBPk=
-----END CERTIFICATE-----
"#;
    const WRONG_CA_PEM: &str = r#"-----BEGIN CERTIFICATE-----
MIIBcTCCARagAwIBAgIULLpkDaosU56MidrE0HEmm65+1n8wCgYIKoZIzj0EAwIw
JDEiMCAGA1UEAwwZTWljaGkgV2ViVUkgd3JvbmcgdGVzdCBDQTAeFw0yMDAxMDEw
MDAwMDBaFw00MDAxMDEwMDAwMDBaMCQxIjAgBgNVBAMMGU1pY2hpIFdlYlVJIHdy
b25nIHRlc3QgQ0EwWTATBgcqhkjOPQIBBggqhkjOPQMBBwNCAARiRy25BTitPDf8
7OEQ9691vCrcifZEYf+8Yk3ye08K6sn3PT52zvirqCzhEqQoVko/KNKuqciTC7uX
uSrWLF6voyYwJDASBgNVHRMBAf8ECDAGAQH/AgEAMA4GA1UdDwEB/wQEAwIBhjAK
BggqhkjOPQQDAgNJADBGAiEAzRXYlq5SI5svUMv8aQVRV3DHtrh3YPsKqGhPWC46
ZYoCIQCvOypWTLGv9N3wDvSn5uPJgTf8JYa0/PNUC9cpZsljpQ==
-----END CERTIFICATE-----
"#;
    const LEAF_DER: &str = "MIIBajCCARCgAwIBAgIUD6+Wk0U9Idyo5VAf82up1gVGf2IwCgYIKoZIzj0EAwIwHjEcMBoGA1UEAwwTTWljaGkgV2ViVUkgdGVzdCBDQTAeFw0yMDAxMDEwMDAwMDBaFw00MDAxMDEwMDAwMDBaMBQxEjAQBgNVBAMMCTEyNy4wLjAuMTBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABCPnVFXKaSXyNbgZhZRVqFdwvI/DJnHF86UZFOA0oHQtkedLGMLzYXCK2oJwLbf21aIkwLm7nTeuoGYo8Jjg/ryjNjA0MAwGA1UdEwEB/wQCMAAwDwYDVR0RBAgwBocEfwAAATATBgNVHSUEDDAKBggrBgEFBQcDATAKBggqhkjOPQQDAgNIADBFAiEA0wlcm74ss6oEL91igI8yd0w5wosBPcd8HQMjQoH1EPcCIEWlItCKxcN2hQy8zPU18kgNGuO1/kUFJ0VlEj5oNuCQ";
    const WRONG_LEAF_DER: &str = "MIIBajCCARCgAwIBAgIUTwu1+ip6nzFXN/gKXJvf4szEIBwwCgYIKoZIzj0EAwIwHjEcMBoGA1UEAwwTTWljaGkgV2ViVUkgdGVzdCBDQTAeFw0yMDAxMDEwMDAwMDBaFw00MDAxMDEwMDAwMDBaMBQxEjAQBgNVBAMMCTEyNy4wLjAuMjBZMBMGByqGSM49AgEGCCqGSM49AwEHA0IABCPnVFXKaSXyNbgZhZRVqFdwvI/DJnHF86UZFOA0oHQtkedLGMLzYXCK2oJwLbf21aIkwLm7nTeuoGYo8Jjg/ryjNjA0MAwGA1UdEwEB/wQCMAAwDwYDVR0RBAgwBocEfwAAAjATBgNVHSUEDDAKBggrBgEFBQcDATAKBggqhkjOPQQDAgNIADBFAiBI0W0pUBQ2FtMtuCK1jU25lyjOy8Z1a+FlXViC0YGjkwIhAOhU2gT6fDiBfDMsnihair2HZabZIziw5eRzWXZoLwt/";
    const KEY_DER: &str = "MIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgRuhuxPBYihIWb6EfKjUFzvR1GnXIT9D6R1ro8aX2bgWhRANCAAQj51RVymkl8jW4GYWUVahXcLyPwyZxxfOlGRTgNKB0LZHnSxjC82FwitqCcC239tWiJMC5u503rqBmKPCY4P68";

    #[tokio::test]
    async fn loopback_wss_checks_trust_hostname_and_exact_authorization() {
        use base64::Engine as _;
        use futures_util::{SinkExt, StreamExt};
        use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer};
        use std::time::Duration;
        use tokio_tungstenite::tungstenite::{
            handshake::server::{Request, Response},
            Message,
        };
        let decode = |value: &str| {
            base64::engine::general_purpose::STANDARD
                .decode(value)
                .unwrap()
        };
        // Positive handshake twice (reconnect); then wrong CA and wrong hostname.
        for (cert, ca, expected) in [
            (LEAF_DER, CA_PEM, true),
            (LEAF_DER, CA_PEM, true),
            (LEAF_DER, WRONG_CA_PEM, false),
            (WRONG_LEAF_DER, CA_PEM, false),
        ] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = format!("wss://{}/api/sync", listener.local_addr().unwrap());
            let server = rustls::ServerConfig::builder_with_provider(Arc::new(
                rustls::crypto::ring::default_provider(),
            ))
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![CertificateDer::from(decode(cert))],
                PrivatePkcs8KeyDer::from(decode(KEY_DER)).into(),
            )
            .unwrap();
            let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(server));
            let ca_file = tempfile::NamedTempFile::new().unwrap();
            std::fs::write(ca_file.path(), ca).unwrap();
            let credentials = serde_json::to_vec(
                &serde_json::json!([{"endpoint":endpoint,"session_token":"fixture-only"}]),
            )
            .unwrap();
            let transport = PeerTransport {
                endpoint: endpoint.clone(),
                authorization: authorization_for(&endpoint, &credentials).unwrap(),
                tls: Some(tls_config(Some(ca_file.path())).unwrap()),
            };
            let serve = async {
                let (tcp, _) = listener.accept().await.unwrap();
                let tls = match acceptor.accept(tcp).await {
                    Ok(tls) => tls,
                    Err(_) => return false,
                };
                let mut ws =
                    tokio_tungstenite::accept_hdr_async(tls, |req: &Request, res: Response| {
                        assert_eq!(req.uri().path(), "/api/sync");
                        assert_eq!(
                            req.headers()
                                .get(AUTHORIZATION)
                                .and_then(|v| v.to_str().ok()),
                            Some("Bearer fixture-only")
                        );
                        Ok(res)
                    })
                    .await
                    .unwrap();
                assert_eq!(
                    ws.next().await.unwrap().unwrap(),
                    Message::Text("fixture".into())
                );
                ws.send(Message::Text("ack".into())).await.unwrap();
                true
            };
            let connect = async {
                match tokio_tungstenite::connect_async_tls_with_config(
                    transport.request(&endpoint).unwrap(),
                    None,
                    false,
                    transport.connector(),
                )
                .await
                {
                    Ok((mut ws, _)) => {
                        ws.send(Message::Text("fixture".into())).await.unwrap();
                        assert_eq!(
                            ws.next().await.unwrap().unwrap(),
                            Message::Text("ack".into())
                        );
                        true
                    }
                    Err(_) => false,
                }
            };
            let (server_ok, client_ok) = tokio::time::timeout(Duration::from_secs(5), async {
                tokio::join!(serve, connect)
            })
            .await
            .expect("bounded loopback handshake");
            assert_eq!((server_ok, client_ok), (expected, expected));
        }
    }
}
