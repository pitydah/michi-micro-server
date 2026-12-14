use axum::{
    extract::{Path, State},
    http::{header, HeaderMap, StatusCode},
    response::{IntoResponse, Response},
    Json,
};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::AppState;

const MAX_ARTWORK_BYTES: usize = 10 * 1024 * 1024;
const ALLOWED_ARTWORK_MIMES: &[&str] = &["image/jpeg", "image/png", "image/webp", "image/gif"];

fn v1_error(
    status: StatusCode,
    code: &str,
    message: &str,
) -> (StatusCode, Json<serde_json::Value>) {
    (
        status,
        Json(serde_json::json!({
            "error": { "code": code, "message": message, "details": {} }
        })),
    )
}

fn build_artwork_response(
    headers: &HeaderMap,
    data: Vec<u8>,
) -> Result<Response, (StatusCode, Json<serde_json::Value>)> {
    if data.is_empty() || data.len() > MAX_ARTWORK_BYTES {
        return Err(v1_error(
            StatusCode::UNPROCESSABLE_ENTITY,
            "ARTWORK_SIZE_INVALID",
            "artwork payload exceeds allowed bounds",
        ));
    }

    let detected_mime = infer::get(&data).map(|t| t.mime_type()).unwrap_or("");
    let mime = if ALLOWED_ARTWORK_MIMES.contains(&detected_mime) {
        detected_mime
    } else {
        return Err(v1_error(
            StatusCode::UNSUPPORTED_MEDIA_TYPE,
            "ARTWORK_MIME_UNSUPPORTED",
            "artwork bytes are not a supported image format",
        ));
    };

    let digest = hex::encode(Sha256::digest(&data));
    let etag = format!("\"{}\"", &digest[..32]);

    if let Some(inm) = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|v| v.to_str().ok())
    {
        if inm.split(',').any(|t| {
            let trimmed = t.trim();
            trimmed == etag || trimmed == "*"
        }) {
            return Ok((
                StatusCode::NOT_MODIFIED,
                [
                    (header::ETAG, etag),
                    (header::CACHE_CONTROL, "private, max-age=86400".to_string()),
                    (header::VARY, "Authorization".to_string()),
                ],
            )
                .into_response());
        }
    }

    Ok((
        [
            (header::CONTENT_TYPE, mime.to_string()),
            (header::ETAG, etag),
            (header::CACHE_CONTROL, "private, max-age=86400".to_string()),
            (header::VARY, "Authorization".to_string()),
            (header::X_CONTENT_TYPE_OPTIONS, "nosniff".to_string()),
        ],
        data,
    )
        .into_response())
}

pub async fn artwork_handler(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Response, (StatusCode, Json<serde_json::Value>)> {
    let track = michi_db::get_track(&state.db, &id)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?
        .ok_or_else(|| {
            v1_error(
                StatusCode::NOT_FOUND,
                "TRACK_NOT_FOUND",
                &format!("track not found: {id}"),
            )
        })?;

    let cache_path = state.config.cache_path.join("artwork");
    let artwork_path = cache_path.join(id.to_string());

    if artwork_path.exists() {
        let data = tokio::fs::read(&artwork_path).await.map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "IO_ERROR",
                &format!("failed to read artwork: {e}"),
            )
        })?;
        return build_artwork_response(&headers, data);
    }

    let path = std::path::Path::new(&track.file_path);
    let candidate = if path.is_absolute() {
        state
            .config
            .music_paths
            .iter()
            .any(|root| michi_core::is_path_inside_library(root, path).unwrap_or(false))
            .then(|| path.to_path_buf())
    } else {
        state.config.music_paths.iter().find_map(|music_path| {
            let full = music_path.join(path);
            michi_core::is_path_inside_library(music_path, &full)
                .unwrap_or(false)
                .then_some(full)
        })
    };
    if let Some(safe_path) = candidate {
        if let Ok(data) = extract_and_cache(&safe_path, &cache_path, &id).await {
            return build_artwork_response(&headers, data);
        }
    }

    Err(v1_error(
        StatusCode::NOT_FOUND,
        "NOT_FOUND",
        "no artwork found",
    ))
}

async fn extract_and_cache(
    path: &std::path::Path,
    cache_path: &std::path::Path,
    id: &Uuid,
) -> Result<Vec<u8>, ()> {
    match michi_metadata::extract_artwork(path) {
        Ok(data) => {
            if data.len() <= MAX_ARTWORK_BYTES {
                tokio::fs::create_dir_all(cache_path).await.ok();
                let _ = tokio::fs::write(cache_path.join(id.to_string()), &data).await;
            }
            Ok(data)
        }
        Err(_) => Err(()),
    }
}
