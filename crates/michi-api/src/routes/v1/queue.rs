use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    Json,
};
use serde::Deserialize;
use uuid::Uuid;

use crate::playback_queue::{
    get_or_create_active_queue, reconcile_active_queue, restore_queue_items_or_degrade,
    snapshot_queue_items, sync_active_queue_to_engine, validate_and_load_tracks, QueueItemBackup,
};
use crate::AppState;

#[derive(Debug, Default, Deserialize)]
pub struct QueuePreconditionsQuery {
    pub queue_id: Option<Uuid>,
    pub expected_queue_version: Option<u64>,
    pub server_boot_id: Option<Uuid>,
}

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

pub async fn queue_handler(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    // R16-08: Acquire shared read barrier so PlaybackEngine snapshot, SQLite queue_items,
    // queue_version, and degraded status are read from one coherent atomic state without
    // blocking concurrent readers or audio decoding I/O.
    let _read_guard = state.queue_coordinator.read_lock().await;
    let snap = state.playback_engine.snapshot().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "ENGINE_UNAVAILABLE",
            &e.to_string(),
        )
    })?;

    let is_playing = matches!(
        snap.lifecycle,
        michi_playback::PlaybackLifecycle::AudioFlowing
            | michi_playback::PlaybackLifecycle::Playing
    );

    let position_ms = if snap.lifecycle == michi_playback::PlaybackLifecycle::Stopped
        || snap.lifecycle == michi_playback::PlaybackLifecycle::Ended
    {
        0
    } else {
        snap.position_ms
    };

    let active_queue_id = get_or_create_active_queue(&state.db).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    let items_rows = sqlx::query_as::<_, (String, String, i64)>(
        "SELECT id, track_id, position FROM queue_items WHERE queue_id = ? ORDER BY position ASC",
    )
    .bind(active_queue_id.to_string())
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    let items = items_rows
        .into_iter()
        .map(|(id, track_id, pos)| {
            serde_json::json!({
                "id": id,
                "track_id": track_id,
                "position": pos,
            })
        })
        .collect::<Vec<_>>();

    let current_index = if let Some(ref cur_tid) = snap.track_id {
        let cur_tid_str = cur_tid.to_string();
        snap.queue_index
            .filter(|&idx| {
                items
                    .get(idx)
                    .and_then(|it| it["track_id"].as_str())
                    .map(|tid| tid == cur_tid_str)
                    .unwrap_or(false)
            })
            .or_else(|| items.iter().position(|it| it["track_id"] == cur_tid_str))
            .map(|pos| pos as u32)
    } else {
        None
    };

    let current_item_id: Option<String> = current_index.and_then(|idx| {
        items
            .get(idx as usize)
            .and_then(|it| it["id"].as_str())
            .map(ToString::to_string)
    });

    Ok(Json(serde_json::json!({
        "queue_id": active_queue_id,
        "queue_version": state.queue_coordinator.version(),
        "server_boot_id": state.queue_coordinator.server_boot_id(),
        "queue_degraded": state.queue_coordinator.is_degraded(),
        "queue_degraded_reason": state.queue_coordinator.degraded_reason(),
        "items_count": items.len(),
        "items": items,
        "current_item_id": current_item_id,
        "current_track_id": snap.track_id,
        "current_index": current_index,
        "position_ms": position_ms,
        "playing": is_playing,
        "volume": snap.volume,
        "shuffle": snap.shuffle,
        "shuffle_enabled": snap.shuffle,
        "repeat": snap.repeat.as_str(),
        "repeat_mode": snap.repeat.as_str(),
    })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueItemsBody {
    pub track_ids: Vec<Uuid>,
    pub position: Option<String>,
    pub after_item_id: Option<Uuid>,
    pub name: Option<String>,
    pub queue_id: Option<Uuid>,
    pub expected_queue_version: Option<u64>,
    pub server_boot_id: Option<Uuid>,
    #[serde(default)]
    pub operation_id: Option<String>,
}

async fn run_queue_idempotent<F, Fut>(
    state: &AppState,
    headers: &axum::http::HeaderMap,
    principal: Option<&crate::access::AuthenticatedPrincipal>,
    namespace: &str,
    body_operation_id: Option<&str>,
    payload_canonical: serde_json::Value,
    op: F,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<
        Output = Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)>,
    >,
{
    let verified_principal = if let Some(p) = principal {
        Some(
            crate::auth::revalidate_principal_at_mutation_boundary(
                state,
                p,
                crate::access::AccessScope::QueueWrite,
            )
            .await?,
        )
    } else {
        None
    };

    let op_id =
        crate::playback_queue::extract_and_validate_idempotency_key(headers, body_operation_id)?;
    let mut guard = if let Some(ref key) = op_id {
        let Some(ref p) = verified_principal else {
            return Err(v1_error(
                StatusCode::UNAUTHORIZED,
                "AUTH_REQUIRED",
                "idempotent queue mutation requires an authenticated principal",
            ));
        };
        use sha2::{Digest, Sha256};
        let hash = hex::encode(Sha256::digest(
            serde_json::to_vec(&payload_canonical).unwrap_or_default(),
        ));
        let server_identity = state.identity.michi_id().to_string();
        match state
            .queue_coordinator
            .begin_idempotent_operation(
                &state.db,
                &p.principal_id,
                &server_identity,
                namespace,
                key,
                &hash,
            )
            .await?
        {
            crate::playback_queue::IdempotencyBeginOutcome::Replay(st, val) => {
                if st.is_success() {
                    return Ok(Json(val));
                }
                return Err((st, Json(val)));
            }
            crate::playback_queue::IdempotencyBeginOutcome::Acquired(g) => Some(g),
        }
    } else {
        None
    };

    if let Some(ref mut g) = guard {
        g.mark_mutation_started();
    }

    match op().await {
        Ok(Json(mut val)) => {
            if let (Some(key), Some(g)) = (op_id, guard) {
                if let Some(obj) = val.as_object_mut() {
                    obj.insert("operation_id".to_string(), serde_json::json!(key));
                    obj.insert("idempotent_replay".to_string(), serde_json::json!(false));
                }
                g.commit("APPLIED", StatusCode::OK, &val).await;
            }
            Ok(Json(val))
        }
        Err((st, Json(err_val))) => {
            if let Some(g) = guard {
                g.commit("REJECTED", st, &err_val).await;
            }
            Err((st, Json(err_val)))
        }
    }
}

pub async fn queue_items_handler(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Json(body): Json<QueueItemsBody>,
) -> Result<Json<serde_json::value::Value>, (StatusCode, Json<serde_json::Value>)> {
    let payload_canon = serde_json::json!({
        "track_ids": body.track_ids,
        "position": body.position,
        "after_item_id": body.after_item_id,
        "queue_id": body.queue_id,
        "expected_queue_version": body.expected_queue_version,
        "server_boot_id": body.server_boot_id,
    });
    let op_id = body.operation_id.clone();
    let state_clone = state.clone();
    run_queue_idempotent(
        &state,
        &headers,
        principal.as_ref().map(|p| &p.0),
        "queue.items.add",
        op_id.as_deref(),
        payload_canon,
        move || queue_items_execute(state_clone, body),
    )
    .await
}

async fn queue_items_execute(
    state: AppState,
    body: QueueItemsBody,
) -> Result<Json<serde_json::value::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    if body.track_ids.is_empty() {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_REQUEST",
            "track_ids cannot be empty",
        ));
    }

    let normalized_position = match body.position.as_deref() {
        None => {
            if body.after_item_id.is_some() {
                "after_item"
            } else {
                "end"
            }
        }
        Some(raw) => match raw.trim().to_ascii_lowercase().as_str() {
            "next" => "next",
            "end" => {
                if body.after_item_id.is_some() {
                    return Err(v1_error(
                        StatusCode::BAD_REQUEST,
                        "CONFLICTING_SELECTORS",
                        "position='end' cannot be combined with after_item_id",
                    ));
                }
                "end"
            }
            other => {
                return Err(v1_error(
                    StatusCode::BAD_REQUEST,
                    "INVALID_REQUEST",
                    &format!("invalid queue insert position '{other}'; expected 'next' or 'end'"),
                ));
            }
        },
    };

    let _mutation_guard = state.queue_coordinator.lock().await;
    state.queue_coordinator.ensure_coherent()?;

    let active_queue_id = get_or_create_active_queue(&state.db).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    state.queue_coordinator.verify_preconditions(
        &active_queue_id,
        body.queue_id,
        body.expected_queue_version,
        body.server_boot_id,
        false,
    )?;

    // P0-04 Functional Truth: All-or-nothing validation against DB, disk, and configured library roots.
    // Intentional duplicate track IDs are preserved as distinct queue item instances.
    let validated_new_tracks =
        validate_and_load_tracks(&state.db, &body.track_ids, &state.config.music_paths).await?;

    let previous_items = snapshot_queue_items(&state.db, &active_queue_id).await?;
    let engine_snap = state.playback_engine.snapshot().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "ENGINE_UNAVAILABLE",
            &e.to_string(),
        )
    })?;

    // Resolve authoritative active queue slot inside the coordinator lock.
    let active_idx: Option<usize> = engine_snap.track_id.and_then(|cur_tid| {
        let cur_tid_str = cur_tid.to_string();
        engine_snap
            .queue_index
            .filter(|&idx| {
                previous_items
                    .get(idx)
                    .map(|it| it.track_id == cur_tid_str)
                    .unwrap_or(false)
            })
            .or_else(|| {
                previous_items
                    .iter()
                    .position(|it| it.track_id == cur_tid_str)
            })
    });

    let (insert_idx, place_next_in_play_order) = if let Some(after_id) = body.after_item_id {
        let after_id_str = after_id.to_string();
        let anchor_idx = previous_items
            .iter()
            .position(|it| it.id == after_id_str)
            .ok_or_else(|| {
                v1_error(
                    StatusCode::NOT_FOUND,
                    "QUEUE_ITEM_NOT_FOUND",
                    &format!("after_item_id {after_id} does not belong to active queue"),
                )
            })?;
        (anchor_idx + 1, active_idx == Some(anchor_idx))
    } else if normalized_position == "next" {
        match active_idx {
            Some(idx) => (idx + 1, true),
            None => (0, true),
        }
    } else {
        (previous_items.len(), false)
    };

    // Pre-validate existing tracks too BEFORE committing SQLite so we never fail mid-sync.
    let existing_track_ids: Vec<Uuid> = previous_items
        .iter()
        .map(|it| {
            Uuid::parse_str(&it.track_id).map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_INVARIANT_VIOLATION",
                    &format!("invalid track UUID '{}' in queue: {e}", it.track_id),
                )
            })
        })
        .collect::<Result<Vec<_>, _>>()?;
    let existing_tracks = if existing_track_ids.is_empty() {
        Vec::new()
    } else {
        validate_and_load_tracks(&state.db, &existing_track_ids, &state.config.music_paths).await?
    };

    let now = chrono::Utc::now().to_rfc3339();
    let mut new_rows: Vec<(String, String, String)> = Vec::with_capacity(body.track_ids.len());
    let mut added_item_ids: Vec<Uuid> = Vec::with_capacity(body.track_ids.len());
    for track_id in &body.track_ids {
        let item_id = Uuid::new_v4();
        added_item_ids.push(item_id);
        new_rows.push((item_id.to_string(), track_id.to_string(), now.clone()));
    }

    let mut final_rows: Vec<(String, String, String)> =
        Vec::with_capacity(previous_items.len() + new_rows.len());
    for item in &previous_items[..insert_idx] {
        final_rows.push((
            item.id.clone(),
            item.track_id.clone(),
            item.added_at.clone(),
        ));
    }
    for row in &new_rows {
        final_rows.push(row.clone());
    }
    for item in &previous_items[insert_idx..] {
        final_rows.push((
            item.id.clone(),
            item.track_id.clone(),
            item.added_at.clone(),
        ));
    }

    let mut final_tracks = Vec::with_capacity(existing_tracks.len() + validated_new_tracks.len());
    final_tracks.extend_from_slice(&existing_tracks[..insert_idx]);
    final_tracks.extend(validated_new_tracks);
    final_tracks.extend_from_slice(&existing_tracks[insert_idx..]);

    let added_items_json: Vec<serde_json::Value> = added_item_ids
        .iter()
        .zip(body.track_ids.iter())
        .enumerate()
        .map(|(offset, (item_id, tid))| {
            serde_json::json!({
                "id": item_id,
                "track_id": tid,
                "position": insert_idx + offset,
            })
        })
        .collect();

    // Atomic SQLite commit of the exact inserted rows and contiguous 0..N-1 positions.
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    if insert_idx == previous_items.len() {
        for (offset, (item_id, tid, added_at)) in new_rows.iter().enumerate() {
            sqlx::query(
                "INSERT INTO queue_items (id, queue_id, track_id, position, added_at) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(item_id)
            .bind(active_queue_id.to_string())
            .bind(tid)
            .bind((insert_idx + offset) as i64)
            .bind(added_at)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })?;
        }
    } else {
        sqlx::query("DELETE FROM queue_items WHERE queue_id = ?")
            .bind(active_queue_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })?;
        for (pos, (item_id, tid, added_at)) in final_rows.iter().enumerate() {
            sqlx::query(
                "INSERT INTO queue_items (id, queue_id, track_id, position, added_at) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(item_id)
            .bind(active_queue_id.to_string())
            .bind(tid)
            .bind(pos as i64)
            .bind(added_at)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })?;
        }
    }

    sqlx::query("UPDATE queues SET updated_at = ? WHERE id = ?")
        .bind(&now)
        .bind(active_queue_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    tx.commit().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    let active_idx_after = active_idx
        .map(|idx| {
            if insert_idx <= idx {
                idx + body.track_ids.len()
            } else {
                idx
            }
        })
        .unwrap_or(0);

    if let Err(engine_err) = state
        .playback_engine
        .insert_queue_items(
            final_tracks,
            insert_idx,
            body.track_ids.len(),
            active_idx_after,
            engine_snap.track_id,
            place_next_in_play_order,
        )
        .await
    {
        return Err(restore_queue_items_or_degrade(
            &state,
            &active_queue_id,
            &previous_items,
            None,
            &engine_err.to_string(),
        )
        .await);
    }

    let queue_version = state.queue_coordinator.bump_version();
    let server_boot_id = state.queue_coordinator.server_boot_id();

    let _ = state.tx.send(
        serde_json::json!({
            "type": "queue_updated",
            "queue_id": active_queue_id,
            "queue_version": queue_version,
            "server_boot_id": server_boot_id,
            "position": normalized_position,
            "added_count": body.track_ids.len(),
            "added_item_ids": added_item_ids,
        })
        .to_string(),
    );

    Ok(Json(serde_json::json!({
        "status": "ok",
        "queue_id": active_queue_id,
        "queue_version": queue_version,
        "server_boot_id": server_boot_id,
        "position": normalized_position,
        "added": body.track_ids.len(),
        "added_item_ids": added_item_ids,
        "added_items": added_items_json,
    })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueJumpBody {
    pub queue_id: Option<Uuid>,
    pub queue_item_id: Option<Uuid>,
    pub index: Option<u32>,
    pub position_ms: Option<u64>,
    pub expected_queue_version: Option<u64>,
    pub server_boot_id: Option<Uuid>,
    #[serde(default)]
    pub operation_id: Option<String>,
}

pub async fn queue_jump_handler(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Json(body): Json<QueueJumpBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let payload_canon = serde_json::json!({
        "queue_id": body.queue_id,
        "queue_item_id": body.queue_item_id,
        "index": body.index,
        "position_ms": body.position_ms,
        "expected_queue_version": body.expected_queue_version,
        "server_boot_id": body.server_boot_id,
    });
    let op_id = body.operation_id.clone();
    let state_clone = state.clone();
    run_queue_idempotent(
        &state,
        &headers,
        principal.as_ref().map(|p| &p.0),
        "queue.jump",
        op_id.as_deref(),
        payload_canon,
        move || queue_jump_execute(state_clone, body),
    )
    .await
}

async fn queue_jump_execute(
    state: AppState,
    body: QueueJumpBody,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    if body.queue_item_id.is_none() && body.index.is_none() {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_REQUEST",
            "either queue_item_id or index must be provided",
        ));
    }

    let _mutation_guard = state.queue_coordinator.lock().await;
    state.queue_coordinator.ensure_coherent()?;

    let active_queue_id = get_or_create_active_queue(&state.db).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    // Canonical jump by queue_item_id strictly requires matching the active queue when queue_id is supplied;
    // legacy index-only jump continues supporting saved-queue promotion.
    let allow_other_queue_id = body.queue_item_id.is_none();
    state.queue_coordinator.verify_preconditions(
        &active_queue_id,
        body.queue_id,
        body.expected_queue_version,
        body.server_boot_id,
        allow_other_queue_id,
    )?;

    let queue_id = body.queue_id.unwrap_or(active_queue_id);

    let items = sqlx::query_as::<_, (String, String, i64)>(
        "SELECT id, track_id, position FROM queue_items WHERE queue_id = ? ORDER BY position ASC",
    )
    .bind(queue_id.to_string())
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    if items.is_empty() {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "QUEUE_EMPTY",
            "queue has no items",
        ));
    }

    let target_index: usize = match (body.queue_item_id, body.index) {
        (Some(target_item_id), maybe_idx) => {
            let target_str = target_item_id.to_string();
            let resolved = items
                .iter()
                .position(|(id, _, _)| id == &target_str)
                .ok_or_else(|| {
                    v1_error(
                        StatusCode::NOT_FOUND,
                        "QUEUE_ITEM_NOT_FOUND",
                        &format!("queue_item_id {target_item_id} not found in queue {queue_id}"),
                    )
                })?;
            if let Some(explicit_idx) = maybe_idx {
                if explicit_idx as usize != resolved {
                    return Err(v1_error(
                        StatusCode::CONFLICT,
                        "CONFLICTING_SELECTORS",
                        &format!(
                            "queue_item_id {target_item_id} resolves to index {resolved}, conflicting with supplied index {explicit_idx}"
                        ),
                    ));
                }
            }
            resolved
        }
        (None, Some(idx)) => {
            if idx as usize >= items.len() {
                return Err(v1_error(
                    StatusCode::BAD_REQUEST,
                    "INVALID_INDEX",
                    &format!(
                        "index {} out of bounds for queue length {}",
                        idx,
                        items.len()
                    ),
                ));
            }
            idx as usize
        }
        (None, None) => unreachable!(),
    };

    let target_item_id_str = items[target_index].0.clone();
    let target_track_id_str = &items[target_index].1;
    let target_track_id = Uuid::parse_str(target_track_id_str).map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "INVALID_TRACK_ID",
            &e.to_string(),
        )
    })?;

    // P0-08: Guarantee the requested queue is loaded and validated before jumping
    let track_ids: Vec<Uuid> = items
        .iter()
        .map(|(_, tid_str, _)| {
            Uuid::parse_str(tid_str).map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "INVALID_TRACK_ID",
                    &e.to_string(),
                )
            })
        })
        .collect::<Result<Vec<_>, _>>()?;

    let validated_tracks =
        validate_and_load_tracks(&state.db, &track_ids, &state.config.music_paths).await?;

    let previous_active_items = if queue_id != active_queue_id {
        Some(snapshot_queue_items(&state.db, &active_queue_id).await?)
    } else {
        None
    };

    let mut effective_item_id = target_item_id_str;
    if queue_id != active_queue_id {
        // V-P0-04: Promote to canonical active-queue in SQLite transaction
        let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await.map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
        sqlx::query("DELETE FROM queue_items WHERE queue_id = ?")
            .bind(active_queue_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })?;
        let now = chrono::Utc::now().to_rfc3339();
        for (pos, tid) in track_ids.iter().enumerate() {
            let item_id = Uuid::new_v4();
            if pos == target_index {
                effective_item_id = item_id.to_string();
            }
            sqlx::query(
                "INSERT INTO queue_items (id, queue_id, track_id, position, added_at) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(item_id.to_string())
            .bind(active_queue_id.to_string())
            .bind(tid.to_string())
            .bind(pos as i64)
            .bind(&now)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })?;
        }
        sqlx::query("UPDATE queues SET updated_at = ? WHERE id = ?")
            .bind(&now)
            .bind(active_queue_id.to_string())
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })?;
        tx.commit().await.map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    }

    // R15-06: Single atomic engine command (`set_queue_and_jump`) so a failure during jump/decoder
    // startup NEVER leaves a partially applied `set_queue` behind.
    let position_ms = body.position_ms.unwrap_or(0);
    if let Err(engine_err) = state
        .playback_engine
        .set_queue_and_jump(validated_tracks, target_index, position_ms)
        .await
    {
        if let Some(prev) = previous_active_items.as_deref() {
            return Err(restore_queue_items_or_degrade(
                &state,
                &active_queue_id,
                prev,
                None,
                &engine_err.to_string(),
            )
            .await);
        }
        return Err(v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            engine_err.error_code(),
            &engine_err.to_string(),
        ));
    }

    let queue_version = state.queue_coordinator.bump_version();
    let server_boot_id = state.queue_coordinator.server_boot_id();

    let _ = state.tx.send(
        serde_json::json!({
            "type": "playback_state_changed",
            "queue_id": active_queue_id,
            "queue_item_id": effective_item_id,
            "track_id": target_track_id,
            "index": target_index,
            "position_ms": position_ms,
            "queue_version": queue_version,
            "server_boot_id": server_boot_id,
        })
        .to_string(),
    );

    Ok(Json(serde_json::json!({
        "status": "ok",
        "queue_id": active_queue_id,
        "queue_item_id": effective_item_id,
        "index": target_index,
        "track_id": target_track_id,
        "position_ms": position_ms,
        "queue_version": queue_version,
        "server_boot_id": server_boot_id,
    })))
}

// ── Queue Transfer (Player → Server) ───────────────────────

#[derive(Debug, Deserialize)]
pub struct QueueTransferBody {
    pub track_ids: Vec<Uuid>,
    pub current_index: u32,
    pub position_ms: u64,
    pub source: String,
    pub queue_id: Option<Uuid>,
    pub expected_queue_version: Option<u64>,
    pub server_boot_id: Option<Uuid>,
}

pub async fn queue_transfer_handler(
    State(state): State<AppState>,
    Json(body): Json<QueueTransferBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    if body.track_ids.is_empty() {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_REQUEST",
            "track_ids must not be empty",
        ));
    }
    if body.current_index as usize >= body.track_ids.len() {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "INVALID_INDEX",
            "current_index exceeds track_ids length",
        ));
    }

    let _mutation_guard = state.queue_coordinator.lock().await;
    state.queue_coordinator.ensure_coherent()?;

    // P0-04 Functional Truth: All-or-nothing validation of every track in transferred queue
    let validated_tracks =
        match validate_and_load_tracks(&state.db, &body.track_ids, &state.config.music_paths).await
        {
            Ok(t) => t,
            Err((StatusCode::NOT_FOUND, _)) => {
                return Err(v1_error(
                    StatusCode::BAD_REQUEST,
                    "UNKNOWN_TRACKS",
                    "tracks not in library",
                ));
            }
            Err(e) => return Err(e),
        };

    let queue_id = get_or_create_active_queue(&state.db).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;
    state.queue_coordinator.verify_preconditions(
        &queue_id,
        body.queue_id,
        body.expected_queue_version,
        body.server_boot_id,
        false,
    )?;
    let previous_items = snapshot_queue_items(&state.db, &queue_id).await?;

    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    // Clear existing active queue items and replace with transferred items
    sqlx::query("DELETE FROM queue_items WHERE queue_id = ?")
        .bind(queue_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    let now = chrono::Utc::now().to_rfc3339();
    let mut item_ids: Vec<Uuid> = Vec::with_capacity(body.track_ids.len());
    for (pos, track_id) in body.track_ids.iter().enumerate() {
        let item_id = Uuid::new_v4();
        item_ids.push(item_id);
        sqlx::query(
            "INSERT INTO queue_items (id, queue_id, track_id, position, added_at) VALUES (?, ?, ?, ?, ?)",
        )
        .bind(item_id.to_string())
        .bind(queue_id.to_string())
        .bind(track_id.to_string())
        .bind(pos as i64)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    }

    tx.commit().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    let session_id = michi_db::save_queue_state(
        &state.db,
        &body.source,
        &body.track_ids,
        body.current_index as i32,
        body.position_ms,
    )
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    // Sync full transferred queue + seek atomically to PlaybackEngine with verified compensating rollback (R15-06)
    let current_tid = body.track_ids.get(body.current_index as usize).copied();
    if let Err(engine_err) = state
        .playback_engine
        .set_queue_and_seek(
            validated_tracks,
            body.current_index as usize,
            current_tid,
            body.position_ms,
        )
        .await
    {
        // Compensate the just-created playback_sessions snapshot row so failed transfer leaves zero stale session
        let _ = sqlx::query("DELETE FROM playback_sessions WHERE id = ?")
            .bind(session_id.to_string())
            .execute(&state.db)
            .await;
        return Err(restore_queue_items_or_degrade(
            &state,
            &queue_id,
            &previous_items,
            None,
            &engine_err.to_string(),
        )
        .await);
    }

    let queue_version = state.queue_coordinator.bump_version();
    let server_boot_id = state.queue_coordinator.server_boot_id();

    let _ = state.tx.send(
        serde_json::json!({
            "type": "queue_transferred",
            "queue_id": queue_id,
            "session_id": session_id,
            "queue_version": queue_version,
            "server_boot_id": server_boot_id,
        })
        .to_string(),
    );

    Ok(Json(serde_json::json!({
        "queue_id": queue_id,
        "queue_version": queue_version,
        "server_boot_id": server_boot_id,
        "item_ids": item_ids,
        "session_id": session_id,
        "accepted": true,
        "current_index": body.current_index,
        "position_ms": body.position_ms,
    })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueReorderBody {
    pub item_ids: Vec<Uuid>,
    pub queue_id: Option<Uuid>,
    pub expected_queue_version: Option<u64>,
    pub server_boot_id: Option<Uuid>,
    #[serde(default)]
    pub operation_id: Option<String>,
}

pub async fn queue_reorder_handler(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Json(body): Json<QueueReorderBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let payload_canon = serde_json::json!({
        "item_ids": body.item_ids,
        "queue_id": body.queue_id,
        "expected_queue_version": body.expected_queue_version,
        "server_boot_id": body.server_boot_id,
    });
    let op_id = body.operation_id.clone();
    let state_clone = state.clone();
    run_queue_idempotent(
        &state,
        &headers,
        principal.as_ref().map(|p| &p.0),
        "queue.reorder",
        op_id.as_deref(),
        payload_canon,
        move || queue_reorder_execute(state_clone, body),
    )
    .await
}

async fn queue_reorder_execute(
    state: AppState,
    body: QueueReorderBody,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    let _mutation_guard = state.queue_coordinator.lock().await;
    state.queue_coordinator.ensure_coherent()?;

    let active_queue_id = get_or_create_active_queue(&state.db).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;
    state.queue_coordinator.verify_preconditions(
        &active_queue_id,
        body.queue_id,
        body.expected_queue_version,
        body.server_boot_id,
        true,
    )?;
    let queue_id = body.queue_id.unwrap_or(active_queue_id);
    let previous_items = snapshot_queue_items(&state.db, &queue_id).await?;

    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    let existing_items = sqlx::query_as::<_, (String, String)>(
        "SELECT id, track_id FROM queue_items WHERE queue_id = ?",
    )
    .bind(queue_id.to_string())
    .fetch_all(&mut *tx)
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    if existing_items.len() != body.item_ids.len() {
        return Err(v1_error(
            StatusCode::BAD_REQUEST,
            "COUNT_MISMATCH",
            &format!(
                "expected {} items, got {}",
                existing_items.len(),
                body.item_ids.len()
            ),
        ));
    }

    let existing_id_set: std::collections::HashSet<String> =
        existing_items.iter().map(|(id, _)| id.clone()).collect();
    let mut seen_ids = std::collections::HashSet::with_capacity(body.item_ids.len());
    for i_id in &body.item_ids {
        let i_id_str = i_id.to_string();
        if !existing_id_set.contains(&i_id_str) {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "UNKNOWN_ITEM_ID",
                &format!("item {i_id} does not belong to queue {queue_id}"),
            ));
        }
        if !seen_ids.insert(i_id_str) {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "DUPLICATE_ITEM_ID",
                &format!("duplicate item_id {i_id} in reorder payload"),
            ));
        }
    }

    let now = chrono::Utc::now().to_rfc3339();
    for (pos, item_id) in body.item_ids.iter().enumerate() {
        let updated =
            sqlx::query("UPDATE queue_items SET position = ? WHERE id = ? AND queue_id = ?")
                .bind(pos as i64)
                .bind(item_id.to_string())
                .bind(queue_id.to_string())
                .execute(&mut *tx)
                .await
                .map_err(|e| {
                    v1_error(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "DATABASE_ERROR",
                        &e.to_string(),
                    )
                })?;

        if updated.rows_affected() == 0 {
            return Err(v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "REORDER_FAILED",
                &format!("failed to update position for item {item_id}"),
            ));
        }
    }

    sqlx::query("UPDATE queues SET updated_at = ? WHERE id = ?")
        .bind(&now)
        .bind(queue_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    tx.commit().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    // P1-03: Sync reordered active queue to engine preserving current_track_id, with verified rollback
    if queue_id == active_queue_id {
        let cur_track_id = match state.playback_engine.snapshot().await {
            Ok(snap) => snap.track_id,
            Err(e) => {
                return Err(restore_queue_items_or_degrade(
                    &state,
                    &queue_id,
                    &previous_items,
                    None,
                    &e.to_string(),
                )
                .await);
            }
        };
        if let Err((_, err_json)) =
            sync_active_queue_to_engine(&state, &queue_id, cur_track_id).await
        {
            let err_msg = err_json.0["error"]["message"]
                .as_str()
                .unwrap_or("runtime queue sync failed")
                .to_string();
            return Err(restore_queue_items_or_degrade(
                &state,
                &queue_id,
                &previous_items,
                None,
                &err_msg,
            )
            .await);
        }
    }

    let queue_version = state.queue_coordinator.bump_version();
    let server_boot_id = state.queue_coordinator.server_boot_id();

    let _ = state.tx.send(
        serde_json::json!({
            "type": "queue_reordered",
            "queue_id": queue_id,
            "queue_version": queue_version,
            "server_boot_id": server_boot_id,
        })
        .to_string(),
    );

    Ok(Json(serde_json::json!({
        "status": "ok",
        "queue_id": queue_id,
        "reordered": body.item_ids.len(),
        "queue_version": queue_version,
        "server_boot_id": server_boot_id,
    })))
}

pub async fn clear_queue_handler(
    State(state): State<AppState>,
    headers: axum::http::HeaderMap,
    principal: Option<axum::extract::Extension<crate::access::AuthenticatedPrincipal>>,
    Path(queue_id): Path<Uuid>,
    Query(precond): Query<QueuePreconditionsQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    let payload_canon = serde_json::json!({
        "queue_id": queue_id,
        "expected_queue_version": precond.expected_queue_version,
        "server_boot_id": precond.server_boot_id,
    });
    let state_clone = state.clone();
    run_queue_idempotent(
        &state,
        &headers,
        principal.as_ref().map(|p| &p.0),
        "queue.clear",
        None,
        payload_canon,
        move || clear_queue_execute(state_clone, queue_id, precond),
    )
    .await
}

async fn clear_queue_execute(
    state: AppState,
    queue_id: Uuid,
    precond: QueuePreconditionsQuery,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    let _mutation_guard = state.queue_coordinator.lock().await;
    state.queue_coordinator.ensure_coherent()?;

    let active_queue_id = get_or_create_active_queue(&state.db).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;
    state.queue_coordinator.verify_preconditions(
        &active_queue_id,
        precond.queue_id,
        precond.expected_queue_version,
        precond.server_boot_id,
        true,
    )?;
    let previous_items = snapshot_queue_items(&state.db, &queue_id).await?;

    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;
    sqlx::query("DELETE FROM queue_items WHERE queue_id = ?")
        .bind(queue_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    let now = chrono::Utc::now().to_rfc3339();
    sqlx::query("UPDATE queues SET updated_at = ? WHERE id = ?")
        .bind(&now)
        .bind(queue_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    tx.commit().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    // V-P0-04: Only clear engine queue if clearing the canonical active queue
    if queue_id == active_queue_id {
        if let Err(engine_err) = state.playback_engine.set_queue(Vec::new(), 0, None).await {
            return Err(restore_queue_items_or_degrade(
                &state,
                &queue_id,
                &previous_items,
                None,
                &engine_err.to_string(),
            )
            .await);
        }
    }

    let queue_version = state.queue_coordinator.bump_version();
    let server_boot_id = state.queue_coordinator.server_boot_id();

    Ok(Json(serde_json::json!({
        "status": "cleared",
        "queue_id": queue_id,
        "queue_version": queue_version,
        "server_boot_id": server_boot_id,
    })))
}

pub async fn queue_delete_handler(
    State(state): State<AppState>,
    Path(queue_id): Path<Uuid>,
    Query(precond): Query<QueuePreconditionsQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    let _mutation_guard = state.queue_coordinator.lock().await;
    state.queue_coordinator.ensure_coherent()?;

    let active_queue_id = get_or_create_active_queue(&state.db).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;
    state.queue_coordinator.verify_preconditions(
        &active_queue_id,
        precond.queue_id,
        precond.expected_queue_version,
        precond.server_boot_id,
        true,
    )?;

    let previous_items = snapshot_queue_items(&state.db, &queue_id).await?;

    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    let queue_name: Option<String> = sqlx::query_scalar("SELECT name FROM queues WHERE id = ?")
        .bind(queue_id.to_string())
        .fetch_optional(&mut *tx)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    let q_name = match queue_name {
        Some(n) => n,
        None => {
            return Err(v1_error(
                StatusCode::NOT_FOUND,
                "NOT_FOUND",
                &format!("queue {queue_id} not found"),
            ));
        }
    };

    let is_active = q_name == "active-queue";

    sqlx::query("DELETE FROM queue_items WHERE queue_id = ?")
        .bind(queue_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    sqlx::query("DELETE FROM queues WHERE id = ?")
        .bind(queue_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    tx.commit().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    // V-P0-04: Only clear engine queue if deleting the canonical active queue
    if is_active {
        if let Err(engine_err) = state.playback_engine.set_queue(Vec::new(), 0, None).await {
            return Err(restore_queue_items_or_degrade(
                &state,
                &queue_id,
                &previous_items,
                Some(&q_name),
                &engine_err.to_string(),
            )
            .await);
        }
    }

    let queue_version = state.queue_coordinator.bump_version();
    let server_boot_id = state.queue_coordinator.server_boot_id();

    Ok(Json(serde_json::json!({
        "status": "deleted",
        "queue_id": queue_id,
        "queue_version": queue_version,
        "server_boot_id": server_boot_id,
    })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueRepeatBody {
    pub mode: Option<String>,
    pub repeat_mode: Option<String>,
}

pub async fn queue_repeat_handler(
    State(state): State<AppState>,
    Json(body): Json<QueueRepeatBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    let parse_mode =
        |raw: &str| -> Result<michi_playback::RepeatMode, (StatusCode, Json<serde_json::Value>)> {
            match raw.trim().to_ascii_lowercase().as_str() {
                "off" | "none" => Ok(michi_playback::RepeatMode::Off),
                "one" | "track" => Ok(michi_playback::RepeatMode::One),
                "all" | "queue" => Ok(michi_playback::RepeatMode::All),
                other => Err(v1_error(
                    StatusCode::BAD_REQUEST,
                    "INVALID_REQUEST",
                    &format!("invalid repeat mode '{other}'; expected off, one, or all"),
                )),
            }
        };
    let mode = match (body.mode.as_deref(), body.repeat_mode.as_deref()) {
        (Some(a), Some(b)) => {
            let ma = parse_mode(a)?;
            let mb = parse_mode(b)?;
            if ma != mb {
                return Err(v1_error(
                    StatusCode::BAD_REQUEST,
                    "CONFLICTING_SELECTORS",
                    "conflicting mode and repeat_mode values",
                ));
            }
            ma
        }
        (Some(a), None) | (None, Some(a)) => parse_mode(a)?,
        (None, None) => {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_REQUEST",
                "mode (or repeat_mode) is required",
            ));
        }
    };
    let _guard = state.queue_coordinator.lock().await;
    state.queue_coordinator.ensure_coherent()?;
    state.playback_engine.set_repeat(mode).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            e.error_code(),
            &e.to_string(),
        )
    })?;
    Ok(Json(serde_json::json!({
        "status": "ok",
        "repeat_mode": mode.as_str(),
        "mode": mode.as_str(),
        "repeat": mode.as_str(),
        "queue_version": state.queue_coordinator.version(),
        "server_boot_id": state.queue_coordinator.server_boot_id(),
    })))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct QueueShuffleBody {
    pub enabled: Option<bool>,
    pub shuffle_enabled: Option<bool>,
}

pub async fn queue_shuffle_handler(
    State(state): State<AppState>,
    Json(body): Json<QueueShuffleBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    let enabled = match (body.enabled, body.shuffle_enabled) {
        (Some(a), Some(b)) => {
            if a != b {
                return Err(v1_error(
                    StatusCode::BAD_REQUEST,
                    "CONFLICTING_SELECTORS",
                    "conflicting enabled and shuffle_enabled values",
                ));
            }
            a
        }
        (Some(v), None) | (None, Some(v)) => v,
        (None, None) => {
            return Err(v1_error(
                StatusCode::BAD_REQUEST,
                "INVALID_REQUEST",
                "enabled (or shuffle_enabled) is required",
            ));
        }
    };
    let _guard = state.queue_coordinator.lock().await;
    state.queue_coordinator.ensure_coherent()?;
    state
        .playback_engine
        .set_shuffle(enabled)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                e.error_code(),
                &e.to_string(),
            )
        })?;
    let queue_version = state.queue_coordinator.bump_version();
    Ok(Json(serde_json::json!({
        "status": "ok",
        "shuffle_enabled": enabled,
        "enabled": enabled,
        "shuffle": enabled,
        "queue_version": queue_version,
        "server_boot_id": state.queue_coordinator.server_boot_id(),
    })))
}

pub async fn queue_item_delete_handler(
    State(state): State<AppState>,
    Path(item_id): Path<Uuid>,
    Query(precond): Query<QueuePreconditionsQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }

    // Serialize queue mutations across concurrent callers without holding a SQLite
    // transaction open while PlaybackEngine performs audio transitions.
    let _mutation_guard = state.queue_coordinator.lock().await;
    state.queue_coordinator.ensure_coherent()?;

    let active_queue_id = get_or_create_active_queue(&state.db).await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;
    state.queue_coordinator.verify_preconditions(
        &active_queue_id,
        precond.queue_id,
        precond.expected_queue_version,
        precond.server_boot_id,
        false,
    )?;

    // 1. Read ordered queue snapshot and current engine state before mutating anything.
    let existing_rows = sqlx::query_as::<_, (String, String, i64, String)>(
        "SELECT id, track_id, position, added_at FROM queue_items WHERE queue_id = ? ORDER BY position ASC",
    )
    .bind(active_queue_id.to_string())
    .fetch_all(&state.db)
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    let engine_snap = state.playback_engine.snapshot().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "ENGINE_UNAVAILABLE",
            &e.to_string(),
        )
    })?;

    // 2. Canonical lookup by queue_item_id (`id`). Legacy fallback by `track_id` deletes
    // AT MOST ONE matching row (preferring the active slot if its track_id matches) so
    // duplicate track entries in a queue are NEVER accidentally bulk-deleted.
    let item_id_str = item_id.to_string();
    let (removed_idx, matched_by) = if let Some(pos) = existing_rows
        .iter()
        .position(|(id, _, _, _)| id == &item_id_str)
    {
        (pos, "queue_item_id")
    } else {
        let active_matching_pos = engine_snap.queue_index.filter(|&idx| {
            existing_rows
                .get(idx)
                .map(|(_, tid, _, _)| tid == &item_id_str)
                .unwrap_or(false)
        });
        let pos = active_matching_pos.or_else(|| {
            existing_rows
                .iter()
                .position(|(_, tid, _, _)| tid == &item_id_str)
        });
        match pos {
            Some(p) => (p, "legacy_track_id"),
            None => {
                return Err(v1_error(
                    StatusCode::NOT_FOUND,
                    "NOT_FOUND",
                    "queue item not found",
                ));
            }
        }
    };

    let (removed_row_id, removed_track_id_str, _removed_orig_pos, _removed_added_at) =
        existing_rows[removed_idx].clone();
    let removed_track_id = Uuid::parse_str(&removed_track_id_str).map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_INVARIANT_VIOLATION",
            &format!("invalid track UUID '{removed_track_id_str}' in queue: {e}"),
        )
    })?;

    // 3. Pre-validate remaining tracks BEFORE mutating SQLite or PlaybackEngine.
    let mut remaining_rows = Vec::with_capacity(existing_rows.len().saturating_sub(1));
    let mut remaining_track_ids = Vec::with_capacity(existing_rows.len().saturating_sub(1));
    for (idx, row) in existing_rows.iter().enumerate() {
        if idx == removed_idx {
            continue;
        }
        let tid = Uuid::parse_str(&row.1).map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_INVARIANT_VIOLATION",
                &format!("invalid track UUID '{}' in queue: {e}", row.1),
            )
        })?;
        remaining_rows.push(row.clone());
        remaining_track_ids.push(tid);
    }

    let remaining_tracks = if remaining_track_ids.is_empty() {
        Vec::new()
    } else {
        validate_and_load_tracks(&state.db, &remaining_track_ids, &state.config.music_paths).await?
    };

    // 4. Atomic SQLite mutation: delete ONLY the single targeted queue_item_id and compact
    // positions to contiguous 0..N-1. Commit BEFORE calling PlaybackEngine.
    let now = chrono::Utc::now().to_rfc3339();
    let mut tx = state.db.begin_with("BEGIN IMMEDIATE").await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    let del_res = sqlx::query("DELETE FROM queue_items WHERE queue_id = ? AND id = ?")
        .bind(active_queue_id.to_string())
        .bind(&removed_row_id)
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;
    if del_res.rows_affected() == 0 {
        return Err(v1_error(
            StatusCode::NOT_FOUND,
            "NOT_FOUND",
            "queue item not found",
        ));
    }

    for (new_pos, (row_id, _, _, _)) in remaining_rows.iter().enumerate() {
        sqlx::query("UPDATE queue_items SET position = ? WHERE queue_id = ? AND id = ?")
            .bind(new_pos as i64)
            .bind(active_queue_id.to_string())
            .bind(row_id)
            .execute(&mut *tx)
            .await
            .map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })?;
    }

    sqlx::query("UPDATE queues SET updated_at = ? WHERE id = ?")
        .bind(&now)
        .bind(active_queue_id.to_string())
        .execute(&mut *tx)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    tx.commit().await.map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    // 5. Coordinate PlaybackEngine transition. If the engine rejects/fails, execute a
    // verified compensating SQLite rollback; if rollback also fails, enter fail-closed
    // degraded state (503 QUEUE_DEGRADED) until explicitly reconciled.
    let remaining_count = remaining_tracks.len();
    if let Err(engine_err) = state
        .playback_engine
        .remove_queue_item(removed_idx, removed_track_id, remaining_tracks)
        .await
    {
        let previous_items: Vec<QueueItemBackup> = existing_rows
            .iter()
            .map(|(id, track_id, position, added_at)| QueueItemBackup {
                id: id.clone(),
                track_id: track_id.clone(),
                position: *position,
                added_at: added_at.clone(),
            })
            .collect();
        return Err(restore_queue_items_or_degrade(
            &state,
            &active_queue_id,
            &previous_items,
            None,
            &engine_err.to_string(),
        )
        .await);
    }

    let queue_version = state.queue_coordinator.bump_version();
    let server_boot_id = state.queue_coordinator.server_boot_id();

    let _ = state.tx.send(
        serde_json::json!({
            "type": "queue_updated",
            "queue_id": active_queue_id,
            "queue_version": queue_version,
            "server_boot_id": server_boot_id,
            "removed_item_id": removed_row_id,
            "remaining_count": remaining_count,
        })
        .to_string(),
    );

    Ok(Json(serde_json::json!({
        "status": "deleted",
        "item_id": item_id,
        "removed_queue_item_id": removed_row_id,
        "removed_track_id": removed_track_id,
        "matched_by": matched_by,
        "remaining_count": remaining_count,
        "queue_version": queue_version,
        "server_boot_id": server_boot_id,
    })))
}

#[derive(Debug, Deserialize)]
pub struct QueueSaveBody {
    pub track_ids: Vec<Uuid>,
    pub current_index: u32,
    pub position_ms: u64,
}

pub async fn queue_save_handler(
    State(state): State<AppState>,
    Json(body): Json<QueueSaveBody>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    let _mutation_guard = state.queue_coordinator.lock().await;
    state.queue_coordinator.ensure_coherent()?;

    let session_id = michi_db::save_queue_state(
        &state.db,
        "saved-queue",
        &body.track_ids,
        body.current_index as i32,
        body.position_ms,
    )
    .await
    .map_err(|e| {
        v1_error(
            StatusCode::INTERNAL_SERVER_ERROR,
            "DATABASE_ERROR",
            &e.to_string(),
        )
    })?;

    Ok(Json(serde_json::json!({
        "status": "saved",
        "session_id": session_id,
        "queue_size": body.track_ids.len(),
        "queue_version": state.queue_coordinator.version(),
    })))
}

/// Explicitly reconciles SQLite active queue state into PlaybackEngine and clears
/// any fail-closed `QUEUE_DEGRADED` status once synchronization succeeds.
pub async fn queue_reconcile_handler(
    State(state): State<AppState>,
    Query(precond): Query<QueuePreconditionsQuery>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    if let Some(expected_boot) = precond.server_boot_id {
        let actual_boot = state.queue_coordinator.server_boot_id();
        if expected_boot != actual_boot {
            return Err(v1_error(
                StatusCode::CONFLICT,
                "SERVER_BOOT_MISMATCH",
                "server restarted since client snapshot; refresh queue state before reconciling",
            ));
        }
    }
    let queue_version = reconcile_active_queue(&state).await?;
    let active_queue_id = get_or_create_active_queue(&state.db).await.ok();
    Ok(Json(serde_json::json!({
        "status": "reconciled",
        "queue_id": active_queue_id,
        "queue_degraded": false,
        "queue_version": queue_version,
        "server_boot_id": state.queue_coordinator.server_boot_id(),
    })))
}

pub async fn queue_saved_handler(
    State(state): State<AppState>,
) -> Result<Json<serde_json::Value>, (StatusCode, Json<serde_json::Value>)> {
    if state.disabled_modules.read().await.contains("playback") {
        return Err(v1_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "MODULE_DISABLED",
            "playback module is disabled",
        ));
    }
    let session = michi_db::get_latest_playback_session(&state.db)
        .await
        .map_err(|e| {
            v1_error(
                StatusCode::INTERNAL_SERVER_ERROR,
                "DATABASE_ERROR",
                &e.to_string(),
            )
        })?;

    match session {
        Some(s) => {
            let queue_items = if let Some(qid) = s.queue_id {
                michi_db::get_queue_items(&state.db, &qid)
                    .await
                    .ok()
                    .unwrap_or_default()
            } else {
                Vec::new()
            };

            Ok(Json(serde_json::json!({
                "found": true,
                "session_id": s.id,
                "queue_id": s.queue_id,
                "current_index": s.current_index,
                "position_ms": s.position_ms,
                "source": s.source,
                "items": queue_items.iter().map(|(tid, pos)| serde_json::json!({
                    "track_id": tid,
                    "position": pos,
                })).collect::<Vec<_>>(),
            })))
        }
        None => {
            let active_id = get_or_create_active_queue(&state.db).await.map_err(|e| {
                v1_error(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "DATABASE_ERROR",
                    &e.to_string(),
                )
            })?;

            let queue_items = michi_db::get_queue_items(&state.db, &active_id)
                .await
                .ok()
                .unwrap_or_default();

            if queue_items.is_empty() {
                Ok(Json(serde_json::json!({
                    "found": false,
                    "queue_id": active_id,
                    "items": [],
                })))
            } else {
                Ok(Json(serde_json::json!({
                    "found": true,
                    "session_id": serde_json::Value::Null,
                    "queue_id": active_id,
                    "current_index": 0,
                    "position_ms": 0,
                    "source": "queue",
                    "items": queue_items.iter().map(|(tid, pos)| serde_json::json!({
                        "track_id": tid,
                        "position": pos,
                    })).collect::<Vec<_>>(),
                })))
            }
        }
    }
}
