use axum::{
    extract::Path,
    http::StatusCode,
    response::{IntoResponse, Response},
    Json,
};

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

pub async fn styles_css() -> impl IntoResponse {
    Response::builder()
        .header("content-type", "text/css; charset=utf-8")
        .header("cache-control", "no-cache, must-revalidate")
        .body(axum::body::Body::from(CSS))
        .unwrap()
}

pub async fn hero_cat_css() -> impl IntoResponse {
    Response::builder()
        .header("content-type", "text/css; charset=utf-8")
        .header("cache-control", "no-cache, must-revalidate")
        .body(axum::body::Body::from(HERO_CAT_CSS))
        .unwrap()
}

pub async fn app_js() -> impl IntoResponse {
    Response::builder()
        .header("content-type", "application/javascript; charset=utf-8")
        .header("cache-control", "no-cache, must-revalidate")
        .body(axum::body::Body::from(JS))
        .unwrap()
}

pub async fn logo_svg() -> impl IntoResponse {
    Response::builder()
        .header("content-type", "image/svg+xml")
        .header("cache-control", "public, max-age=86400")
        .body(axum::body::Body::from(LOGO))
        .unwrap()
}

pub async fn favicon_svg() -> impl IntoResponse {
    Response::builder()
        .header("content-type", "image/svg+xml")
        .header("cache-control", "public, max-age=86400")
        .body(axum::body::Body::from(FAVICON_SVG))
        .unwrap()
}

pub async fn favicon_png() -> impl IntoResponse {
    Response::builder()
        .header("content-type", "image/png")
        .header("cache-control", "public, max-age=86400")
        .body(axum::body::Body::from(FAVICON_PNG))
        .unwrap()
}

fn png_response(bytes: &'static [u8]) -> Response {
    Response::builder()
        .header("content-type", "image/png")
        .header("cache-control", "public, max-age=86400")
        .body(axum::body::Body::from(bytes))
        .unwrap()
}

pub async fn icon_180_png() -> impl IntoResponse {
    png_response(ICON_180_PNG)
}

pub async fn icon_192_png() -> impl IntoResponse {
    png_response(ICON_192_PNG)
}

pub async fn icon_512_png() -> impl IntoResponse {
    png_response(ICON_512_PNG)
}

pub async fn hero_cat_webp() -> impl IntoResponse {
    Response::builder()
        .header("content-type", "image/webp")
        .header("cache-control", "public, max-age=86400")
        .body(axum::body::Body::from(HERO_CAT))
        .unwrap()
}

// Curated Fluent UI icons, embedded in binary and bounded by an exact allowlist.
pub async fn fluent_icon_svg(Path(name): Path<String>) -> Result<Response, StatusCode> {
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
    Ok(Response::builder()
        .header("content-type", "image/svg+xml")
        .header("cache-control", "public, max-age=86400")
        .header("x-content-type-options", "nosniff")
        .body(axum::body::Body::from(svg))
        .unwrap())
}

pub async fn i18n_handler(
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
    Ok(Response::builder()
        .header("content-type", "application/json; charset=utf-8")
        .header("cache-control", "no-cache, must-revalidate")
        .body(axum::body::Body::from(data))
        .unwrap())
}
