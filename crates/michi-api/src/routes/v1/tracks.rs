use axum::{
    extract::{Extension, Path, Query, State},
    http::{HeaderMap, HeaderValue, StatusCode},
    Json,
};
use base64::Engine;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::access::AuthenticatedPrincipal;
use crate::AppState;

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

fn v1_error_with_details(
    status: StatusCode,
    code: &str,
    message: &str,
    details: serde_json::Value,
) -> (StatusCode, Json<serde_json::Value>) {
    (
        status,
        Json(serde_json::json!({
            "error": { "code": code, "message": message, "details": details }
        })),
    )
}

// ── R4-B01 / R4-B02: HMAC-SHA256 Authenticated Keyset Cursor (`cur2_<b64>.<mac>`) ─

#[derive(Debug, Serialize, Deserialize)]
struct KeysetCursorEnvelope<K> {
    v: u8,
    sid: String,
    ep: String,
    fh: String,
    sort: String,
    rev: String,
    sh: String,
    approx_off: i64,
    k: K,
}

fn hash_short(input: &str) -> String {
    let d = hex::encode(Sha256::digest(input.as_bytes()));
    d[..16].to_string()
}

fn principal_scope_hash(principal: Option<&AuthenticatedPrincipal>) -> String {
    match principal {
        Some(p) => {
            let mut s = format!("{}:", p.principal_id);
            for sc in &p.scopes {
                s.push_str(sc.as_str());
                s.push(',');
            }
            hash_short(&s)
        }
        None => "anon".to_string(),
    }
}

#[allow(clippy::too_many_arguments)]
pub fn encode_hmac_keyset_cursor<K: Serialize>(
    hmac_key: &[u8; 32],
    server_id: &str,
    endpoint: &str,
    filter_key: &str,
    sort_key: &str,
    catalog_revision: &str,
    scope_hash: &str,
    approx_off: i64,
    keyset: K,
) -> String {
    let payload = KeysetCursorEnvelope {
        v: 2,
        sid: server_id.to_string(),
        ep: endpoint.to_string(),
        fh: hash_short(filter_key),
        sort: sort_key.to_string(),
        rev: catalog_revision.to_string(),
        sh: scope_hash.to_string(),
        approx_off,
        k: keyset,
    };
    let bytes = serde_json::to_vec(&payload).unwrap_or_default();
    let payload_b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(&bytes);
    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, hmac_key);
    let tag = ring::hmac::sign(&key, payload_b64.as_bytes());
    let mac_b64 = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(tag.as_ref());
    format!("cur2_{payload_b64}.{mac_b64}")
}

enum DecodedCursor<K> {
    LegacyNumericOffset(i64),
    AuthenticatedKeyset {
        expected_revision: String,
        approx_off: i64,
        keyset: K,
    },
}

fn decode_and_verify_hmac_cursor<K: for<'de> Deserialize<'de>>(
    raw: &str,
    hmac_key: &[u8; 32],
    expected_server_id: &str,
    expected_endpoint: &str,
    expected_filter_key: &str,
    expected_sort_key: &str,
    expected_scope_hash: &str,
) -> Result<DecodedCursor<K>, (StatusCode, Json<serde_json::Value>)> {
    let trimmed = raw.trim();
    if let Ok(numeric) = trimmed.parse::<i64>() {
        if numeric < 0 {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_CURSOR",
                "numeric cursor must be non-negative",
            ));
        }
        return Ok(DecodedCursor::LegacyNumericOffset(numeric));
    }

    let Some(rest) = trimmed.strip_prefix("cur2_") else {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_CURSOR",
            "cursor must be an authenticated cur2_* token or a non-negative legacy numeric offset",
        ));
    };

    let Some((payload_b64, mac_b64)) = rest.split_once('.') else {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_CURSOR",
            "malformed authenticated cursor structure",
        ));
    };

    let mac_bytes = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(mac_b64)
        .map_err(|_| {
            v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_CURSOR",
                "malformed cursor MAC encoding",
            )
        })?;

    let key = ring::hmac::Key::new(ring::hmac::HMAC_SHA256, hmac_key);
    ring::hmac::verify(&key, payload_b64.as_bytes(), &mac_bytes).map_err(|_| {
        v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_CURSOR",
            "cursor signature verification failed (tampered or foreign server cursor)",
        )
    })?;

    let decoded = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(payload_b64)
        .map_err(|_| {
            v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_CURSOR",
                "malformed base64url cursor payload",
            )
        })?;
    let payload: KeysetCursorEnvelope<K> = serde_json::from_slice(&decoded).map_err(|_| {
        v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_CURSOR",
            "corrupt authenticated cursor payload",
        )
    })?;

    if payload.v != 2
        || payload.approx_off < 0
        || payload.sid != expected_server_id
        || payload.ep != expected_endpoint
        || payload.fh != hash_short(expected_filter_key)
        || payload.sort != expected_sort_key
        || payload.sh != expected_scope_hash
    {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_CURSOR",
            "cursor is bound to a different server, endpoint, sort order, filter, or principal scope",
        ));
    }

    Ok(DecodedCursor::AuthenticatedKeyset {
        expected_revision: payload.rev,
        approx_off: payload.approx_off,
        keyset: payload.k,
    })
}

fn validate_limit_and_page_size(
    limit: Option<i64>,
    page_size: Option<i64>,
    page: Option<i64>,
    offset: Option<i64>,
) -> Result<(), (StatusCode, Json<serde_json::Value>)> {
    if let (Some(l), Some(ps)) = (limit, page_size) {
        if l != ps {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "CONFLICTING_PAGINATION_PARAMS",
                "limit and pageSize conflict; specify only one or matching values",
            ));
        }
    }
    if let Some(l) = limit.or(page_size) {
        if l <= 0 {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_PAGINATION_PARAM",
                "limit/pageSize must be positive",
            ));
        }
    }
    if let Some(p) = page {
        if p <= 0 {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_PAGINATION_PARAM",
                "page must be >= 1",
            ));
        }
    }
    if let Some(o) = offset {
        if o < 0 {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_PAGINATION_PARAM",
                "offset must be >= 0",
            ));
        }
    }
    Ok(())
}

// ── Album & Track DTOs (Zero Host Path Leakage) ───────────────────────────────

#[derive(Debug, Deserialize)]
pub struct TracksQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub page: Option<i64>,
    #[serde(alias = "pageSize")]
    pub page_size: Option<i64>,
    pub cursor: Option<String>,
}

pub fn deterministic_album_id(title: &str, artist: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(title.trim().to_ascii_lowercase().as_bytes());
    hasher.update([0u8]);
    hasher.update(artist.trim().to_ascii_lowercase().as_bytes());
    let digest = hex::encode(hasher.finalize());
    format!("alb_{}", &digest[..16])
}

pub fn indexed_album_to_json(album: &michi_db::IndexedAlbumRecord) -> serde_json::Value {
    serde_json::json!({
        "id": album.album_id,
        "legacy_alias_id": album.legacy_alias_id,
        "title": album.title,
        "artist": album.artist,
        "year": album.year,
        "genre": album.genre,
        "track_count": album.track_count,
        "cover_id": album.cover_id,
        "duration_ms": album.duration_ms,
        "starred": album.starred,
        "rating": album.rating,
    })
}

pub fn album_to_json(album: &michi_db::CatalogAlbumSummary) -> serde_json::Value {
    let (album_id, legacy_alias_id, _, _, _) = michi_db::compute_album_release_key_and_ids(
        Some(&album.title),
        Some(&album.artist),
        Some(&album.artist),
        album.year,
    );
    serde_json::json!({
        "id": album_id,
        "legacy_alias_id": legacy_alias_id,
        "title": album.title,
        "artist": album.artist,
        "year": album.year,
        "genre": album.genre,
        "track_count": album.track_count,
        "cover_id": album.cover_id,
        "duration_ms": album.duration_ms,
        "starred": album.starred,
        "rating": album.rating,
    })
}

pub fn track_to_safe_json(track: michi_core::Track) -> serde_json::Value {
    let track_id = track.id;
    let (album_id, legacy_album_id, _, _, _) = michi_db::compute_album_release_key_and_ids(
        track.album.as_deref(),
        track.album_artist.as_deref(),
        track.artist.as_deref(),
        track.year,
    );

    serde_json::json!({
        "id": track_id,
        "title": track.title,
        "artist": track.artist,
        "album": track.album,
        "album_id": album_id,
        "legacy_album_id": legacy_album_id,
        "album_artist": track.album_artist,
        "duration_ms": track.duration_ms,
        "format": track.format.as_str(),
        "sample_rate": track.sample_rate,
        "bit_depth": track.bit_depth,
        "channels": track.channels,
        "cover_id": track.artwork_id,
        "artwork_id": track.artwork_id,
        "genre": track.genre,
        "year": track.year,
        "track_number": track.track_number,
        "disc_number": track.disc_number,
        "created_at": track.created_at,
        "updated_at": track.updated_at,
        "stream_url": format!("/api/v1/stream/{}", track_id),
        "download_url": format!("/api/v1/download/{}", track_id),
        "starred": track.starred,
        "rating": track.rating,
        "starred_at": track.starred_at,
        "replaygain_track_gain": track.replaygain_track_gain,
        "replaygain_track_peak": track.replaygain_track_peak,
    })
}

// ── GET /api/v1/tracks (R3-C01 Snapshot Pagination + Bound Cursor) ────────────

pub async fn tracks_handler(
    State(state): State<AppState>,
    principal: Option<Extension<AuthenticatedPrincipal>>,
    Query(query): Query<TracksQuery>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    validate_limit_and_page_size(query.limit, query.page_size, query.page, query.offset)?;

    let server_id = state.identity.michi_id().to_base64url();
    let scope_hash = principal_scope_hash(principal.as_ref().map(|p| &p.0));

    let has_paging_params = query.limit.is_some()
        || query.offset.is_some()
        || query.page.is_some()
        || query.page_size.is_some()
        || query.cursor.is_some();

    let limit = if let Some(l) = query.limit.or(query.page_size) {
        l.clamp(1, 500)
    } else if has_paging_params {
        50
    } else {
        // Bounded cap protects server memory even on 100k+ libraries when legacy caller omits limit.
        500
    };

    let has_explicit_legacy_offset = query.offset.is_some() || query.page.is_some();

    let decoded_cursor = if let Some(ref raw_cursor) = query.cursor {
        Some(
            decode_and_verify_hmac_cursor::<michi_db::TrackKeysetCursor>(
                raw_cursor,
                &state.cursor_hmac_key,
                &server_id,
                "/api/v1/tracks",
                "",
                "default_v1",
                &scope_hash,
            )?,
        )
    } else {
        None
    };

    let (tracks, total, catalog_revision, has_more, offset, next_keyset) = match decoded_cursor {
        Some(DecodedCursor::AuthenticatedKeyset {
            expected_revision,
            approx_off,
            keyset,
        }) => {
            // Single SQLite read-snapshot: atomic revision verification + O(log N) keyset seek!
            match michi_db::get_catalog_tracks_keyset_snapshot(
                &state.db,
                Some(&expected_revision),
                Some(&keyset),
                limit,
            )
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })? {
                michi_db::TracksKeysetSnapshotOutcome::Ok {
                    tracks,
                    total,
                    catalog_revision,
                    has_more,
                    next_keyset,
                } => (
                    tracks,
                    total,
                    catalog_revision,
                    has_more,
                    approx_off,
                    next_keyset,
                ),
                michi_db::TracksKeysetSnapshotOutcome::StaleCursor {
                    expected_revision,
                    actual_revision,
                } => {
                    return Err(v1_error_with_details(
                        StatusCode::CONFLICT,
                        "STALE_CURSOR",
                        "catalog changed since cursor was issued; restart pagination from page 1",
                        serde_json::json!({
                            "cursor_catalog_revision": expected_revision,
                            "actual_catalog_revision": actual_revision,
                        }),
                    ));
                }
            }
        }
        Some(DecodedCursor::LegacyNumericOffset(off)) => {
            let (tracks, total, catalog_revision) =
                michi_db::get_catalog_tracks_snapshot_paged(&state.db, limit, off)
                    .await
                    .map_err(|e| {
                        v1_error(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "DATABASE_ERROR",
                            &e.to_string(),
                        )
                    })?;
            let returned = tracks.len() as i64;
            let has_more = off.saturating_add(returned) < total;
            let next_keyset = if has_more {
                tracks.last().map(michi_db::TrackKeysetCursor::from_track)
            } else {
                None
            };
            (tracks, total, catalog_revision, has_more, off, next_keyset)
        }
        None if has_explicit_legacy_offset => {
            let off = if let Some(o) = query.offset {
                o.max(0)
            } else if let Some(p) = query.page {
                (p.max(1) - 1).saturating_mul(limit)
            } else {
                0
            };
            let (tracks, total, catalog_revision) =
                michi_db::get_catalog_tracks_snapshot_paged(&state.db, limit, off)
                    .await
                    .map_err(|e| {
                        v1_error(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "DATABASE_ERROR",
                            &e.to_string(),
                        )
                    })?;
            let returned = tracks.len() as i64;
            let has_more = off.saturating_add(returned) < total;
            let next_keyset = if has_more {
                tracks.last().map(michi_db::TrackKeysetCursor::from_track)
            } else {
                None
            };
            (tracks, total, catalog_revision, has_more, off, next_keyset)
        }
        None => {
            // Canonical page 1: single SQLite read-snapshot + O(log N) keyset index scan!
            match michi_db::get_catalog_tracks_keyset_snapshot(&state.db, None, None, limit)
                .await
                .map_err(|e| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "DATABASE_ERROR",
                        &e.to_string(),
                    )
                })? {
                michi_db::TracksKeysetSnapshotOutcome::Ok {
                    tracks,
                    total,
                    catalog_revision,
                    has_more,
                    next_keyset,
                } => (tracks, total, catalog_revision, has_more, 0, next_keyset),
                michi_db::TracksKeysetSnapshotOutcome::StaleCursor { .. } => unreachable!(),
            }
        }
    };

    let returned = tracks.len() as i64;
    let next_offset = if has_more {
        Some(offset.saturating_add(returned))
    } else {
        None
    };
    let next_cursor_token = next_keyset.map(|ks| {
        encode_hmac_keyset_cursor(
            &state.cursor_hmac_key,
            &server_id,
            "/api/v1/tracks",
            "",
            "default_v1",
            &catalog_revision,
            &scope_hash,
            offset.saturating_add(returned),
            ks,
        )
    });
    let page = (offset / limit) + 1;

    let safe_tracks: Vec<serde_json::Value> = tracks.into_iter().map(track_to_safe_json).collect();

    let mut headers = HeaderMap::new();
    if let Ok(v) = HeaderValue::from_str(&catalog_revision) {
        headers.insert("X-Michi-Catalog-Revision", v);
    }
    if let Ok(v) = HeaderValue::from_str(&total.to_string()) {
        headers.insert("X-Michi-Total-Tracks", v);
    }
    if !has_paging_params && has_more {
        headers.insert(
            "X-Michi-Pagination-Truncated",
            HeaderValue::from_static("true"),
        );
    }

    Ok((
        headers,
        Json(serde_json::json!({
            "tracks": safe_tracks,
            "total": total,
            "limit": limit,
            "offset": offset,
            "page": page,
            "page_size": limit,
            "has_more": has_more,
            "next_cursor": next_offset,
            "next_cursor_token": next_cursor_token,
            "catalog_revision": catalog_revision,
            "truncated_default_window": !has_paging_params && has_more,
        })),
    ))
}

pub async fn track_handler(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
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

    Ok(Json(track_to_safe_json(track)))
}

// ── GET /api/v1/albums & /api/v1/albums/:id (R3-C02 Indexed SQL Pagination) ──

#[derive(Debug, Deserialize)]
pub struct AlbumsQuery {
    pub page: Option<i64>,
    #[serde(alias = "pageSize")]
    pub page_size: Option<i64>,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub cursor: Option<String>,
    pub q: Option<String>,
}

/// GET /api/v1/albums
///
/// True indexed SQL-paginated album catalog backed by `catalog_albums` (`O(limit)` memory
/// even at 100,000+ tracks), compatible with Mobile `ListResponse<AlbumDto>` (`items`, `total`,
/// `page`, `page_size`) and cursor consumers (`albums`, `next_cursor`, `next_cursor_token`).
pub async fn albums_handler(
    State(state): State<AppState>,
    principal: Option<Extension<AuthenticatedPrincipal>>,
    Query(query): Query<AlbumsQuery>,
) -> Result<(HeaderMap, Json<serde_json::Value>), (StatusCode, Json<serde_json::Value>)> {
    validate_limit_and_page_size(query.limit, query.page_size, query.page, query.offset)?;

    let server_id = state.identity.michi_id().to_base64url();
    let scope_hash = principal_scope_hash(principal.as_ref().map(|p| &p.0));
    let filter_key = query
        .q
        .as_deref()
        .map(str::trim)
        .unwrap_or("")
        .to_lowercase();

    let limit = query.limit.or(query.page_size).unwrap_or(50).clamp(1, 200);
    let has_explicit_legacy_offset = query.offset.is_some() || query.page.is_some();

    let decoded_cursor = if let Some(ref raw_cursor) = query.cursor {
        Some(
            decode_and_verify_hmac_cursor::<michi_db::AlbumKeysetCursor>(
                raw_cursor,
                &state.cursor_hmac_key,
                &server_id,
                "/api/v1/albums",
                &filter_key,
                "default_v1",
                &scope_hash,
            )?,
        )
    } else {
        None
    };

    let (albums, total, catalog_revision, has_more, offset, next_keyset) = match decoded_cursor {
        Some(DecodedCursor::AuthenticatedKeyset {
            expected_revision,
            approx_off,
            keyset,
        }) => {
            match michi_db::get_catalog_albums_keyset_snapshot(
                &state.db,
                query.q.as_deref(),
                Some(&expected_revision),
                Some(&keyset),
                limit,
            )
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })? {
                michi_db::AlbumsKeysetSnapshotOutcome::Ok {
                    albums,
                    total,
                    catalog_revision,
                    has_more,
                    next_keyset,
                } => (
                    albums,
                    total,
                    catalog_revision,
                    has_more,
                    approx_off,
                    next_keyset,
                ),
                michi_db::AlbumsKeysetSnapshotOutcome::StaleCursor {
                    expected_revision,
                    actual_revision,
                } => {
                    return Err(v1_error_with_details(
                        StatusCode::CONFLICT,
                        "STALE_CURSOR",
                        "catalog changed since cursor was issued; restart pagination from page 1",
                        serde_json::json!({
                            "cursor_catalog_revision": expected_revision,
                            "actual_catalog_revision": actual_revision,
                        }),
                    ));
                }
            }
        }
        Some(DecodedCursor::LegacyNumericOffset(off)) => {
            let (albums, total, catalog_revision) =
                michi_db::list_albums_indexed_paged(&state.db, query.q.as_deref(), limit, off)
                    .await
                    .map_err(|e| {
                        v1_error(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "DATABASE_ERROR",
                            &e.to_string(),
                        )
                    })?;
            let returned = albums.len() as i64;
            let has_more = off.saturating_add(returned) < total;
            let next_keyset = if has_more {
                albums.last().map(michi_db::AlbumKeysetCursor::from_album)
            } else {
                None
            };
            (albums, total, catalog_revision, has_more, off, next_keyset)
        }
        None if has_explicit_legacy_offset => {
            let off = if let Some(o) = query.offset {
                o.max(0)
            } else if let Some(p) = query.page {
                (p.max(1) - 1).saturating_mul(limit)
            } else {
                0
            };
            let (albums, total, catalog_revision) =
                michi_db::list_albums_indexed_paged(&state.db, query.q.as_deref(), limit, off)
                    .await
                    .map_err(|e| {
                        v1_error(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "DATABASE_ERROR",
                            &e.to_string(),
                        )
                    })?;
            let returned = albums.len() as i64;
            let has_more = off.saturating_add(returned) < total;
            let next_keyset = if has_more {
                albums.last().map(michi_db::AlbumKeysetCursor::from_album)
            } else {
                None
            };
            (albums, total, catalog_revision, has_more, off, next_keyset)
        }
        None => {
            match michi_db::get_catalog_albums_keyset_snapshot(
                &state.db,
                query.q.as_deref(),
                None,
                None,
                limit,
            )
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })? {
                michi_db::AlbumsKeysetSnapshotOutcome::Ok {
                    albums,
                    total,
                    catalog_revision,
                    has_more,
                    next_keyset,
                } => (albums, total, catalog_revision, has_more, 0, next_keyset),
                michi_db::AlbumsKeysetSnapshotOutcome::StaleCursor { .. } => unreachable!(),
            }
        }
    };

    let page_items: Vec<serde_json::Value> = albums.iter().map(indexed_album_to_json).collect();
    let returned = page_items.len() as i64;
    let next_offset = if has_more {
        Some(offset.saturating_add(returned))
    } else {
        None
    };
    let next_cursor_token = next_keyset.map(|ks| {
        encode_hmac_keyset_cursor(
            &state.cursor_hmac_key,
            &server_id,
            "/api/v1/albums",
            &filter_key,
            "default_v1",
            &catalog_revision,
            &scope_hash,
            offset.saturating_add(returned),
            ks,
        )
    });
    let page = (offset / limit) + 1;

    let mut headers = HeaderMap::new();
    if let Ok(v) = HeaderValue::from_str(&catalog_revision) {
        headers.insert("X-Michi-Catalog-Revision", v);
    }

    Ok((
        headers,
        Json(serde_json::json!({
            "items": page_items,
            "albums": page_items,
            "total": total,
            "page": page,
            "page_size": limit,
            "limit": limit,
            "offset": offset,
            "has_more": has_more,
            "next_cursor": next_offset,
            "next_cursor_token": next_cursor_token,
            "catalog_revision": catalog_revision,
        })),
    ))
}

#[derive(Debug, Deserialize, Default)]
pub struct AlbumDetailQuery {
    pub limit: Option<i64>,
    pub offset: Option<i64>,
}

/// GET /api/v1/albums/:id
///
/// O(1) indexed album lookup by canonical `alb_v2_<24hex>` ID or unique `legacy_alias_id`
/// (`alb_<16hex>`). Explicitly returns `409 AMBIGUOUS_ALBUM_ALIAS` when a legacy alias maps
/// to multiple distinct releases (e.g. different years/editions); NEVER falls back to arbitrary title matching.
pub async fn album_detail_handler(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(query): Query<AlbumDetailQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let limit = query.limit.unwrap_or(500).clamp(1, 500);
    let offset = query.offset.unwrap_or(0).max(0);

    let found = match michi_db::get_album_indexed_by_id(&state.db, id.trim())
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })? {
        michi_db::AlbumLookupOutcome::Found(alb) => alb,
        michi_db::AlbumLookupOutcome::NotFound => {
            return Err(v1_error(
                StatusCode::NOT_FOUND,
                "ALBUM_NOT_FOUND",
                &format!("album not found: {id}"),
            ));
        }
        michi_db::AlbumLookupOutcome::AmbiguousLegacyAlias { candidates } => {
            return Err(v1_error_with_details(
                StatusCode::CONFLICT,
                "AMBIGUOUS_ALBUM_ALIAS",
                "legacy album alias matches multiple releases; query using a canonical alb_v2_* id",
                serde_json::json!({ "candidates": candidates }),
            ));
        }
    };

    let (tracks, total_tracks) =
        michi_db::get_tracks_for_album_id_paged(&state.db, &found.album_id, limit, offset)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })?;

    let returned = tracks.len() as i64;
    let has_more = offset.saturating_add(returned) < total_tracks;
    let safe_tracks: Vec<serde_json::Value> = tracks.into_iter().map(track_to_safe_json).collect();

    Ok(Json(serde_json::json!({
        "album": indexed_album_to_json(&found),
        "tracks": safe_tracks,
        "total": total_tracks,
        "limit": limit,
        "offset": offset,
        "has_more": has_more,
    })))
}

// ── GET /api/v1/search ────────────────────────────────────────────────────────

#[derive(Debug, Deserialize)]
pub struct SearchQuery {
    pub q: String,
    pub limit: Option<i64>,
    pub offset: Option<i64>,
    pub cursor: Option<String>,
}

pub async fn search_handler(
    State(state): State<AppState>,
    principal: Option<Extension<AuthenticatedPrincipal>>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if let Some(l) = query.limit {
        if l <= 0 {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_PAGINATION_PARAM",
                "limit must be positive",
            ));
        }
    }
    let limit = query.limit.unwrap_or(50).clamp(1, 200);
    let q_trimmed = query.q.trim();
    let server_id = state.identity.michi_id().to_base64url();
    let scope_hash = principal_scope_hash(principal.as_ref().map(|p| &p.0));

    if q_trimmed.is_empty() {
        return Ok(Json(serde_json::json!({
            "tracks": [],
            "results": [],
            "total": 0,
            "limit": limit,
            "offset": 0,
            "has_more": false,
        })));
    }

    let filter_key = q_trimmed.to_lowercase();
    let (tracks, total, offset, has_more, catalog_revision, next_cursor_token) = if let Some(
        ref raw_cursor,
    ) = query.cursor
    {
        let decoded = match decode_and_verify_hmac_cursor::<michi_db::TrackKeysetCursor>(
            raw_cursor,
            &state.cursor_hmac_key,
            &server_id,
            "/api/v1/search",
            &filter_key,
            "search_v2",
            &scope_hash,
        ) {
            Ok(d) => d,
            Err(v2_err) => {
                // SD03 (DEF-05 / AD06): Distinguish an authentic pre-TC02 HMAC-signed `search_v1`
                // cursor (valid HMAC, server_id, endpoint, filter, and principal scope) from
                // tampered/foreign tokens. Return typed 409 STALE_CURSOR so clients cleanly restart
                // on page 1 using keyset `search_v2` without weakening signature/context checks.
                if raw_cursor.trim().starts_with("cur2_")
                    && decode_and_verify_hmac_cursor::<i64>(
                        raw_cursor,
                        &state.cursor_hmac_key,
                        &server_id,
                        "/api/v1/search",
                        &filter_key,
                        "search_v1",
                        &scope_hash,
                    )
                    .is_ok()
                {
                    return Err((
                        StatusCode::CONFLICT,
                        Json(serde_json::json!({
                            "error": {
                                "code": "STALE_CURSOR",
                                "message": "legacy search_v1 cursor superseded by search_v2 keyset; restart search from first page",
                                "details": {
                                    "cursor_version_migrated": true,
                                    "from_sort": "search_v1",
                                    "to_sort": "search_v2"
                                }
                            }
                        })),
                    ));
                }
                return Err(v2_err);
            }
        };
        match decoded {
            DecodedCursor::LegacyNumericOffset(off) => {
                let (_, rev) = michi_db::count_tracks_and_revision(&state.db)
                    .await
                    .map_err(|e| {
                        v1_error(
                            StatusCode::INTERNAL_SERVER_ERROR,
                            "DATABASE_ERROR",
                            &e.to_string(),
                        )
                    })?;
                let (tracks, total) =
                    michi_db::search_tracks_paged(&state.db, q_trimmed, limit, off)
                        .await
                        .map_err(|e| {
                            v1_error(
                                StatusCode::INTERNAL_SERVER_ERROR,
                                "DATABASE_ERROR",
                                &e.to_string(),
                            )
                        })?;
                let returned = tracks.len() as i64;
                let has_more = off.saturating_add(returned) < total;
                let next_tok = if has_more {
                    tracks.last().map(|last| {
                        encode_hmac_keyset_cursor(
                            &state.cursor_hmac_key,
                            &server_id,
                            "/api/v1/search",
                            &filter_key,
                            "search_v2",
                            &rev,
                            &scope_hash,
                            off.saturating_add(returned),
                            michi_db::TrackKeysetCursor::from_track(last),
                        )
                    })
                } else {
                    None
                };
                (tracks, total, off, has_more, rev, next_tok)
            }
            DecodedCursor::AuthenticatedKeyset {
                expected_revision,
                approx_off,
                keyset,
            } => {
                match michi_db::search_tracks_keyset_snapshot(
                    &state.db,
                    q_trimmed,
                    limit,
                    Some(&keyset),
                    Some(&expected_revision),
                )
                .await
                .map_err(|e| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "DATABASE_ERROR",
                        &e.to_string(),
                    )
                })? {
                    michi_db::TracksKeysetSnapshotOutcome::StaleCursor {
                        expected_revision,
                        actual_revision,
                    } => {
                        return Err(v1_error_with_details(
                            StatusCode::CONFLICT,
                            "STALE_CURSOR",
                            "catalog changed since cursor was issued; restart search from page 1",
                            serde_json::json!({
                                "cursor_catalog_revision": expected_revision,
                                "actual_catalog_revision": actual_revision,
                            }),
                        ));
                    }
                    michi_db::TracksKeysetSnapshotOutcome::Ok {
                        tracks,
                        total,
                        catalog_revision,
                        has_more,
                        next_keyset,
                    } => {
                        let next_off = approx_off.saturating_add(tracks.len() as i64);
                        let next_tok = next_keyset.map(|nk| {
                            encode_hmac_keyset_cursor(
                                &state.cursor_hmac_key,
                                &server_id,
                                "/api/v1/search",
                                &filter_key,
                                "search_v2",
                                &catalog_revision,
                                &scope_hash,
                                next_off,
                                nk,
                            )
                        });
                        (
                            tracks,
                            total,
                            approx_off,
                            has_more,
                            catalog_revision,
                            next_tok,
                        )
                    }
                }
            }
        }
    } else if let Some(explicit_off) = query.offset.filter(|&o| o > 0) {
        let (_, rev) = michi_db::count_tracks_and_revision(&state.db)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })?;
        let (tracks, total) =
            michi_db::search_tracks_paged(&state.db, q_trimmed, limit, explicit_off)
                .await
                .map_err(|e| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "DATABASE_ERROR",
                        &e.to_string(),
                    )
                })?;
        let returned = tracks.len() as i64;
        let has_more = explicit_off.saturating_add(returned) < total;
        let next_tok = if has_more {
            tracks.last().map(|last| {
                encode_hmac_keyset_cursor(
                    &state.cursor_hmac_key,
                    &server_id,
                    "/api/v1/search",
                    &filter_key,
                    "search_v2",
                    &rev,
                    &scope_hash,
                    explicit_off.saturating_add(returned),
                    michi_db::TrackKeysetCursor::from_track(last),
                )
            })
        } else {
            None
        };
        (tracks, total, explicit_off, has_more, rev, next_tok)
    } else {
        match michi_db::search_tracks_keyset_snapshot(&state.db, q_trimmed, limit, None, None)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })? {
            michi_db::TracksKeysetSnapshotOutcome::Ok {
                tracks,
                total,
                catalog_revision,
                has_more,
                next_keyset,
            } => {
                let next_off = tracks.len() as i64;
                let next_tok = next_keyset.map(|nk| {
                    encode_hmac_keyset_cursor(
                        &state.cursor_hmac_key,
                        &server_id,
                        "/api/v1/search",
                        &filter_key,
                        "search_v2",
                        &catalog_revision,
                        &scope_hash,
                        next_off,
                        nk,
                    )
                });
                (tracks, total, 0, has_more, catalog_revision, next_tok)
            }
            michi_db::TracksKeysetSnapshotOutcome::StaleCursor { .. } => unreachable!(),
        }
    };
    let safe_tracks: Vec<serde_json::Value> = tracks.into_iter().map(track_to_safe_json).collect();

    Ok(Json(serde_json::json!({
        "tracks": safe_tracks,
        "results": safe_tracks,
        "total": total,
        "limit": limit,
        "offset": offset,
        "has_more": has_more,
        "next_cursor_token": next_cursor_token,
        "catalog_revision": catalog_revision,
    })))
}
