use axum::{
    extract::Path,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::OnceLock;

const CSS: &str = include_str!("../static/styles.css");
const HERO_CAT_CSS: &str = include_str!("../static/hero-cat.css");
const JS: &str = include_str!("../static/app.js");
const LOGO: &[u8] = include_bytes!("../static/assets/michi-logo.svg");
const FAVICON_SVG: &[u8] = include_bytes!("../static/assets/michi-micro-server.svg");
const ICON_180_PNG: &[u8] = include_bytes!("../static/assets/michi-micro-server-180.png");
const ICON_192_PNG: &[u8] = include_bytes!("../static/assets/michi-micro-server-192.png");
const ICON_512_PNG: &[u8] = include_bytes!("../static/assets/michi-micro-server-512.png");
const HERO_CAT: &[u8] = include_bytes!("../static/assets/michi-hero-cat.webp");

const I18N_EN: &str = include_str!("../static/i18n/en.json");
const I18N_ES: &str = include_str!("../static/i18n/es.json");
const I18N_PT: &str = include_str!("../static/i18n/pt.json");
const I18N_DE: &str = include_str!("../static/i18n/de.json");
const I18N_FR: &str = include_str!("../static/i18n/fr.json");
const I18N_IT: &str = include_str!("../static/i18n/it.json");
const I18N_RU: &str = include_str!("../static/i18n/ru.json");
const I18N_ZH: &str = include_str!("../static/i18n/zh.json");
const I18N_JA: &str = include_str!("../static/i18n/ja.json");

fn compute_strong_etag(bytes: &[u8]) -> String {
    let digest = hex::encode(Sha256::digest(bytes));
    format!("\"{}\"", &digest[..32])
}

/// R4-D09: Precompute strong ETags once per process for every embedded static asset
/// (zero per-request SHA-256 hashing).
fn cached_etag(cell: &'static OnceLock<String>, bytes: &'static [u8]) -> &'static str {
    cell.get_or_init(|| compute_strong_etag(bytes)).as_str()
}

fn if_none_match_matches(headers: &HeaderMap, etag: &str) -> bool {
    headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
        .map(|raw| {
            raw.split(',').any(|token| {
                let t = token.trim();
                t == "*" || t == etag || t.strip_prefix("W/") == Some(etag)
            })
        })
        .unwrap_or(false)
}

fn static_asset_response(
    headers: &HeaderMap,
    content_type: &'static str,
    cache_control: &'static str,
    bytes: &'static [u8],
    etag: &'static str,
    nosniff: bool,
) -> Response {
    if if_none_match_matches(headers, etag) {
        let mut b = Response::builder()
            .status(StatusCode::NOT_MODIFIED)
            .header(header::ETAG, etag)
            .header(header::CACHE_CONTROL, cache_control)
            .header(header::VARY, "Accept-Encoding");
        if nosniff {
            b = b.header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
        }
        return b.body(axum::body::Body::empty()).unwrap();
    }

    let mut b = Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, content_type)
        .header(header::ETAG, etag)
        .header(header::CACHE_CONTROL, cache_control)
        .header(header::VARY, "Accept-Encoding");
    if nosniff {
        b = b.header(header::X_CONTENT_TYPE_OPTIONS, "nosniff");
    }
    b.body(axum::body::Body::from(bytes)).unwrap()
}

pub async fn styles_css(headers: HeaderMap) -> impl IntoResponse {
    static ETAG: OnceLock<String> = OnceLock::new();
    let bytes = CSS.as_bytes();
    static_asset_response(
        &headers,
        "text/css; charset=utf-8",
        "no-cache, must-revalidate",
        bytes,
        cached_etag(&ETAG, bytes),
        false,
    )
}

pub async fn hero_cat_css(headers: HeaderMap) -> impl IntoResponse {
    static ETAG: OnceLock<String> = OnceLock::new();
    let bytes = HERO_CAT_CSS.as_bytes();
    static_asset_response(
        &headers,
        "text/css; charset=utf-8",
        "no-cache, must-revalidate",
        bytes,
        cached_etag(&ETAG, bytes),
        false,
    )
}

pub async fn app_js(headers: HeaderMap) -> impl IntoResponse {
    static ETAG: OnceLock<String> = OnceLock::new();
    let bytes = JS.as_bytes();
    static_asset_response(
        &headers,
        "application/javascript; charset=utf-8",
        "no-cache, must-revalidate",
        bytes,
        cached_etag(&ETAG, bytes),
        false,
    )
}

pub async fn logo_svg(headers: HeaderMap) -> impl IntoResponse {
    static ETAG: OnceLock<String> = OnceLock::new();
    static_asset_response(
        &headers,
        "image/svg+xml",
        "public, max-age=86400",
        LOGO,
        cached_etag(&ETAG, LOGO),
        true,
    )
}

pub async fn favicon_svg(headers: HeaderMap) -> impl IntoResponse {
    static ETAG: OnceLock<String> = OnceLock::new();
    static_asset_response(
        &headers,
        "image/svg+xml",
        "public, max-age=86400",
        FAVICON_SVG,
        cached_etag(&ETAG, FAVICON_SVG),
        true,
    )
}

/// LC-18: `/static/assets/michi-micro-server.png` is byte-for-byte identical to the
/// 512px PNG icon; serve both routes from the single embedded `ICON_512_PNG` source
/// and shared ETag cache so the 92 KB asset is never duplicated in the binary.
pub async fn favicon_png(headers: HeaderMap) -> impl IntoResponse {
    icon_512_png(headers).await
}

fn png_response(
    headers: &HeaderMap,
    bytes: &'static [u8],
    cell: &'static OnceLock<String>,
) -> Response {
    static_asset_response(
        headers,
        "image/png",
        "public, max-age=86400",
        bytes,
        cached_etag(cell, bytes),
        true,
    )
}

pub async fn icon_180_png(headers: HeaderMap) -> impl IntoResponse {
    static ETAG: OnceLock<String> = OnceLock::new();
    png_response(&headers, ICON_180_PNG, &ETAG)
}

pub async fn icon_192_png(headers: HeaderMap) -> impl IntoResponse {
    static ETAG: OnceLock<String> = OnceLock::new();
    png_response(&headers, ICON_192_PNG, &ETAG)
}

pub async fn icon_512_png(headers: HeaderMap) -> impl IntoResponse {
    static ETAG: OnceLock<String> = OnceLock::new();
    png_response(&headers, ICON_512_PNG, &ETAG)
}

pub async fn hero_cat_webp(headers: HeaderMap) -> impl IntoResponse {
    static ETAG: OnceLock<String> = OnceLock::new();
    static_asset_response(
        &headers,
        "image/webp",
        "public, max-age=86400",
        HERO_CAT,
        cached_etag(&ETAG, HERO_CAT),
        true,
    )
}

// Curated Fluent UI icons, embedded in binary and bounded by an exact allowlist.
fn fluent_icon_source(name: &str) -> Option<&'static str> {
    let svg: &'static str = match name {
        "overview.svg" => include_str!("../static/assets/icons/fluent/overview.svg"),
        "general.svg" => include_str!("../static/assets/icons/fluent/general.svg"),
        "library.svg" => include_str!("../static/assets/icons/fluent/library.svg"),
        "streaming.svg" => include_str!("../static/assets/icons/fluent/streaming.svg"),
        "devices.svg" => include_str!("../static/assets/icons/fluent/devices.svg"),
        "integrations.svg" => include_str!("../static/assets/icons/fluent/integrations.svg"),
        "maintenance.svg" => include_str!("../static/assets/icons/fluent/maintenance.svg"),
        "advanced.svg" => include_str!("../static/assets/icons/fluent/advanced.svg"),
        "empty.svg" => include_str!("../static/assets/icons/fluent/empty.svg"),
        "warning.svg" => include_str!("../static/assets/icons/fluent/warning.svg"),
        "lock.svg" => include_str!("../static/assets/icons/fluent/lock.svg"),
        "star.svg" => include_str!("../static/assets/icons/fluent/star.svg"),
        "history.svg" => include_str!("../static/assets/icons/fluent/history.svg"),
        "phone.svg" => include_str!("../static/assets/icons/fluent/phone.svg"),
        "desktop.svg" => include_str!("../static/assets/icons/fluent/desktop.svg"),
        "server.svg" => include_str!("../static/assets/icons/fluent/server.svg"),
        "play.svg" => include_str!("../static/assets/icons/fluent/play.svg"),
        "stop.svg" => include_str!("../static/assets/icons/fluent/stop.svg"),
        "shuffle.svg" => include_str!("../static/assets/icons/fluent/shuffle.svg"),
        "repeat.svg" => include_str!("../static/assets/icons/fluent/repeat.svg"),
        "list.svg" => include_str!("../static/assets/icons/fluent/list.svg"),
        "mic.svg" => include_str!("../static/assets/icons/fluent/mic.svg"),
        "question.svg" => include_str!("../static/assets/icons/fluent/question.svg"),
        "moon.svg" => include_str!("../static/assets/icons/fluent/moon.svg"),
        "community.svg" => include_str!("../static/assets/icons/fluent/community.svg"),
        "check.svg" => include_str!("../static/assets/icons/fluent/check.svg"),
        "open.svg" => include_str!("../static/assets/icons/fluent/open.svg"),
        "cast.svg" => include_str!("../static/assets/icons/fluent/cast.svg"),
        "add.svg" => include_str!("../static/assets/icons/fluent/add.svg"),
        "album.svg" => include_str!("../static/assets/icons/fluent/album.svg"),
        "arrow-down.svg" => include_str!("../static/assets/icons/fluent/arrow-down.svg"),
        "back.svg" => include_str!("../static/assets/icons/fluent/back.svg"),
        "clock.svg" => include_str!("../static/assets/icons/fluent/clock.svg"),
        "delete.svg" => include_str!("../static/assets/icons/fluent/delete.svg"),
        "dismiss.svg" => include_str!("../static/assets/icons/fluent/dismiss.svg"),
        "error.svg" => include_str!("../static/assets/icons/fluent/error.svg"),
        "flow.svg" => include_str!("../static/assets/icons/fluent/flow.svg"),
        "folder.svg" => include_str!("../static/assets/icons/fluent/folder.svg"),
        "info.svg" => include_str!("../static/assets/icons/fluent/info.svg"),
        "link.svg" => include_str!("../static/assets/icons/fluent/link.svg"),
        "menu.svg" => include_str!("../static/assets/icons/fluent/menu.svg"),
        "pause.svg" => include_str!("../static/assets/icons/fluent/pause.svg"),
        "person.svg" => include_str!("../static/assets/icons/fluent/person.svg"),
        "pulse.svg" => include_str!("../static/assets/icons/fluent/pulse.svg"),
        "refresh.svg" => include_str!("../static/assets/icons/fluent/refresh.svg"),
        "scan.svg" => include_str!("../static/assets/icons/fluent/scan.svg"),
        "search.svg" => include_str!("../static/assets/icons/fluent/search.svg"),
        "star-filled.svg" => include_str!("../static/assets/icons/fluent/star-filled.svg"),
        "sun.svg" => include_str!("../static/assets/icons/fluent/sun.svg"),
        _ => return None,
    };
    Some(svg)
}

const FLUENT_ICON_NAMES: [&str; 49] = [
    "overview.svg",
    "general.svg",
    "library.svg",
    "streaming.svg",
    "devices.svg",
    "integrations.svg",
    "maintenance.svg",
    "advanced.svg",
    "empty.svg",
    "warning.svg",
    "lock.svg",
    "star.svg",
    "history.svg",
    "phone.svg",
    "desktop.svg",
    "server.svg",
    "play.svg",
    "stop.svg",
    "shuffle.svg",
    "repeat.svg",
    "list.svg",
    "mic.svg",
    "question.svg",
    "moon.svg",
    "community.svg",
    "check.svg",
    "open.svg",
    "cast.svg",
    "add.svg",
    "album.svg",
    "arrow-down.svg",
    "back.svg",
    "clock.svg",
    "delete.svg",
    "dismiss.svg",
    "error.svg",
    "flow.svg",
    "folder.svg",
    "info.svg",
    "link.svg",
    "menu.svg",
    "pause.svg",
    "person.svg",
    "pulse.svg",
    "refresh.svg",
    "scan.svg",
    "search.svg",
    "star-filled.svg",
    "sun.svg",
];

fn fluent_icon_table() -> &'static HashMap<&'static str, (&'static [u8], String)> {
    static TABLE: OnceLock<HashMap<&'static str, (&'static [u8], String)>> = OnceLock::new();
    TABLE.get_or_init(|| {
        FLUENT_ICON_NAMES
            .into_iter()
            .filter_map(|name| {
                let bytes = fluent_icon_source(name)?.as_bytes();
                Some((name, (bytes, compute_strong_etag(bytes))))
            })
            .collect()
    })
}

pub async fn fluent_icon_svg(
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<Response, StatusCode> {
    let (bytes, etag) = fluent_icon_table()
        .get(name.as_str())
        .ok_or(StatusCode::NOT_FOUND)?;
    Ok(static_asset_response(
        &headers,
        "image/svg+xml",
        "public, max-age=86400",
        bytes,
        etag.as_str(),
        true,
    ))
}

fn i18n_table() -> &'static HashMap<&'static str, (&'static [u8], String)> {
    static TABLE: OnceLock<HashMap<&'static str, (&'static [u8], String)>> = OnceLock::new();
    TABLE.get_or_init(|| {
        [
            ("en", I18N_EN),
            ("es", I18N_ES),
            ("pt", I18N_PT),
            ("de", I18N_DE),
            ("fr", I18N_FR),
            ("it", I18N_IT),
            ("ru", I18N_RU),
            ("zh", I18N_ZH),
            ("ja", I18N_JA),
        ]
        .into_iter()
        .map(|(k, v)| (k, (v.as_bytes(), compute_strong_etag(v.as_bytes()))))
        .collect()
    })
}

pub async fn i18n_handler(
    headers: HeaderMap,
    Path(lang): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    let table = i18n_table();
    let (bytes, etag) = table
        .get(lang.as_str())
        .or_else(|| table.get("en"))
        .expect("en locale embedded");
    Ok(static_asset_response(
        &headers,
        "application/json; charset=utf-8",
        "no-cache, must-revalidate",
        bytes,
        etag.as_str(),
        false,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn precomputed_etag_returns_304_on_if_none_match() {
        let resp1 = app_js(HeaderMap::new()).await.into_response();
        assert_eq!(resp1.status(), StatusCode::OK);
        let etag = resp1
            .headers()
            .get(header::ETAG)
            .expect("ETag present")
            .clone();

        let mut hdrs = HeaderMap::new();
        hdrs.insert(header::IF_NONE_MATCH, etag.clone());
        let resp2 = app_js(hdrs).await.into_response();
        assert_eq!(resp2.status(), StatusCode::NOT_MODIFIED);
        assert_eq!(resp2.headers().get(header::ETAG), Some(&etag));

        // Ensure all 49 Fluent icons are pre-indexed.
        assert_eq!(fluent_icon_table().len(), 49);
        let mut icon_hdrs = HeaderMap::new();
        let icon_resp = fluent_icon_svg(HeaderMap::new(), Path("overview.svg".to_string()))
            .await
            .expect("overview icon exists");
        let icon_etag = icon_resp.headers().get(header::ETAG).unwrap().clone();
        icon_hdrs.insert(header::IF_NONE_MATCH, icon_etag);
        let icon_304 = fluent_icon_svg(icon_hdrs, Path("overview.svg".to_string()))
            .await
            .unwrap();
        assert_eq!(icon_304.status(), StatusCode::NOT_MODIFIED);

        // LC-18: favicon_png and icon_512_png serve the single embedded 512px PNG with identical ETag.
        let fav_resp = favicon_png(HeaderMap::new()).await.into_response();
        let i512_resp = icon_512_png(HeaderMap::new()).await.into_response();
        assert_eq!(fav_resp.status(), StatusCode::OK);
        assert_eq!(i512_resp.status(), StatusCode::OK);
        assert_eq!(
            fav_resp.headers().get(header::ETAG),
            i512_resp.headers().get(header::ETAG)
        );
    }
}
