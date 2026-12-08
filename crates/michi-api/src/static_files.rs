use axum::{
    extract::Path,
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use sha2::{Digest, Sha256};

const CSS: &str = include_str!("../static/styles.css");
const HERO_CAT_CSS: &str = include_str!("../static/hero-cat.css");
const JS: &str = include_str!("../static/app.js");
const LOGO: &[u8] = include_bytes!("../static/assets/michi-logo.svg");
const FAVICON_SVG: &[u8] = include_bytes!("../static/assets/michi-micro-server.svg");
const FAVICON_PNG: &[u8] = include_bytes!("../static/assets/michi-micro-server.png");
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
    nosniff: bool,
) -> Response {
    let etag = compute_strong_etag(bytes);
    if if_none_match_matches(headers, &etag) {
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
    static_asset_response(
        &headers,
        "text/css; charset=utf-8",
        "no-cache, must-revalidate",
        CSS.as_bytes(),
        false,
    )
}

pub async fn hero_cat_css(headers: HeaderMap) -> impl IntoResponse {
    static_asset_response(
        &headers,
        "text/css; charset=utf-8",
        "no-cache, must-revalidate",
        HERO_CAT_CSS.as_bytes(),
        false,
    )
}

pub async fn app_js(headers: HeaderMap) -> impl IntoResponse {
    static_asset_response(
        &headers,
        "application/javascript; charset=utf-8",
        "no-cache, must-revalidate",
        JS.as_bytes(),
        false,
    )
}

pub async fn logo_svg(headers: HeaderMap) -> impl IntoResponse {
    static_asset_response(
        &headers,
        "image/svg+xml",
        "public, max-age=86400",
        LOGO,
        true,
    )
}

pub async fn favicon_svg(headers: HeaderMap) -> impl IntoResponse {
    static_asset_response(
        &headers,
        "image/svg+xml",
        "public, max-age=86400",
        FAVICON_SVG,
        true,
    )
}

pub async fn favicon_png(headers: HeaderMap) -> impl IntoResponse {
    static_asset_response(
        &headers,
        "image/png",
        "public, max-age=86400",
        FAVICON_PNG,
        true,
    )
}

fn png_response(headers: &HeaderMap, bytes: &'static [u8]) -> Response {
    static_asset_response(headers, "image/png", "public, max-age=86400", bytes, true)
}

pub async fn icon_180_png(headers: HeaderMap) -> impl IntoResponse {
    png_response(&headers, ICON_180_PNG)
}

pub async fn icon_192_png(headers: HeaderMap) -> impl IntoResponse {
    png_response(&headers, ICON_192_PNG)
}

pub async fn icon_512_png(headers: HeaderMap) -> impl IntoResponse {
    png_response(&headers, ICON_512_PNG)
}

pub async fn hero_cat_webp(headers: HeaderMap) -> impl IntoResponse {
    static_asset_response(
        &headers,
        "image/webp",
        "public, max-age=86400",
        HERO_CAT,
        true,
    )
}

// Curated Fluent UI icons, embedded in binary and bounded by an exact allowlist.
pub async fn fluent_icon_svg(
    headers: HeaderMap,
    Path(name): Path<String>,
) -> Result<Response, StatusCode> {
    let svg: &'static str = match name.as_str() {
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
        _ => return Err(StatusCode::NOT_FOUND),
    };
    Ok(static_asset_response(
        &headers,
        "image/svg+xml",
        "public, max-age=86400",
        svg.as_bytes(),
        true,
    ))
}

pub async fn i18n_handler(
    headers: HeaderMap,
    Path(lang): Path<String>,
) -> Result<impl IntoResponse, (StatusCode, Json<serde_json::Value>)> {
    let data = match lang.as_str() {
        "en" => I18N_EN,
        "es" => I18N_ES,
        "pt" => I18N_PT,
        "de" => I18N_DE,
        "fr" => I18N_FR,
        "it" => I18N_IT,
        "ru" => I18N_RU,
        "zh" => I18N_ZH,
        "ja" => I18N_JA,
        _ => I18N_EN,
    };
    Ok(static_asset_response(
        &headers,
        "application/json; charset=utf-8",
        "no-cache, must-revalidate",
        data.as_bytes(),
        false,
    ))
}
