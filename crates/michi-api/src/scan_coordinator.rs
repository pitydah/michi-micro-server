//! Unified root-aware library scan coordinator (LC-19 / LC-DEF-04 / TC06).
//!
//! Single authoritative scan coordinator shared by ALL 6 scan entrypoints:
//! 1. Legacy `POST /api/library/scan` (`library.rs`)
//! 2. V1 `POST /api/v1/library/scan` (`routes/v1/library.rs`)
//! 3. Background job worker (`kind == "scan"`)
//! 4. OpenSubsonic `/rest/startScan` & `/rest/getScanStatus` (via injected `ScanTrigger`)
//! 5. Daily library integrity & reconciliation cron (`lib.rs`)
//! 6. Filesystem watcher re-enable reconciliation (`lib.rs`)
//!
//! Guarantees:
//! - True single-flight leadership with generation-tracked coalescing: concurrent callers
//!   wait on `Notify` for the active/coalesced pass and return its outcome without triggering
//!   redundant extra scans.
//! - RAII `ActiveScanGuard` ensures `scanning=false`, `running=false`, and waiter notification
//!   even on future cancellation, early return, or panic (never wedges).
//! - Mount-availability probe (`read_dir`) per root BEFORE scanning; missing/offline/partial/cancelled
//!   roots NEVER delete existing catalog rows.
//! - Real `CancellationToken` propagation into `michi_scanner::scan_root_cancellable` and
//!   `michi_scanner::reconcile_root`.

use sqlx::SqlitePool;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex as StdMutex};
use tokio::sync::{broadcast, watch};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct ScanOutcome {
    pub scanned: usize,
    pub saved: usize,
    pub skipped_unavailable_roots: usize,
    pub cancelled: bool,
}

#[derive(Debug, Default)]
struct CoordinatorState {
    running: bool,
    current_gen: u64,
    completed_gen: u64,
    notify_seq: u64,
    pending_rerun: bool,
    pending_roots: Vec<PathBuf>,
    last_outcome: Option<Result<ScanOutcome, String>>,
    /// Bounded ring of recent `(gen, scanned_roots, outcome)` so waiters match their exact covered roots.
    gen_outcomes: Vec<(u64, Vec<PathBuf>, Result<ScanOutcome, String>)>,
    total_passes_executed: u64,
}

#[derive(Debug)]
pub struct ScanCoordinator {
    scanning: Arc<AtomicBool>,
    last_scan_count: Arc<AtomicU64>,
    state: Arc<StdMutex<CoordinatorState>>,
    gen_tx: Arc<watch::Sender<u64>>,
}

struct ActiveScanGuard {
    scanning: Arc<AtomicBool>,
    state: Arc<StdMutex<CoordinatorState>>,
    gen_tx: Arc<watch::Sender<u64>>,
}

impl Drop for ActiveScanGuard {
    fn drop(&mut self) {
        self.scanning.store(false, Ordering::SeqCst);
        let notify = if let Ok(mut st) = self.state.lock() {
            st.running = false;
            st.notify_seq = st.notify_seq.wrapping_add(1);
            st.notify_seq
        } else {
            0
        };
        let _ = self.gen_tx.send(notify);
    }
}

impl Default for ScanCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl ScanCoordinator {
    pub fn new() -> Self {
        let (gen_tx, _gen_rx) = watch::channel(0u64);
        Self {
            scanning: Arc::new(AtomicBool::new(false)),
            last_scan_count: Arc::new(AtomicU64::new(0)),
            state: Arc::new(StdMutex::new(CoordinatorState::default())),
            gen_tx: Arc::new(gen_tx),
        }
    }

    pub fn is_scanning(&self) -> bool {
        self.scanning.load(Ordering::SeqCst)
    }

    pub fn last_scan_count(&self) -> u64 {
        self.last_scan_count.load(Ordering::SeqCst)
    }

    /// Observable total scan passes executed (for coalescing / single-flight verification).
    pub fn total_passes_executed(&self) -> u64 {
        self.state
            .lock()
            .map(|s| s.total_passes_executed)
            .unwrap_or(0)
    }

    /// Returns shared atomic handles for OpenSubsonic `ScanStatusProvider` parity.
    pub fn status_handles(&self) -> (Arc<AtomicBool>, Arc<AtomicU64>) {
        (self.scanning.clone(), self.last_scan_count.clone())
    }

    fn merge_roots(target: &mut Vec<PathBuf>, incoming: &[PathBuf]) {
        for root in incoming {
            if !target.contains(root) {
                target.push(root.clone());
            }
        }
    }

    /// Non-blocking trigger used by asynchronous APIs such as OpenSubsonic `startScan`.
    /// Returns `true` if a new background scan was started immediately, or `false` if a scan is
    /// already running (still queueing `music_paths` AND spawning a coalesced successor task so
    /// late disjoint roots are never stranded if the active leader is cancelled or reaches its burst cap).
    pub fn trigger_background_scan(
        self: &Arc<Self>,
        db: SqlitePool,
        music_paths: Vec<PathBuf>,
        cancel: CancellationToken,
        tx: Option<broadcast::Sender<String>>,
    ) -> bool {
        let already_running = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.running {
                Self::merge_roots(&mut st.pending_roots, &music_paths);
                st.pending_rerun = true;
                true
            } else {
                false
            }
        };
        let coord = Arc::clone(self);
        tokio::spawn(async move {
            let _ = coord
                .run_library_scan(&db, &music_paths, cancel, tx.as_ref(), None)
                .await;
        });
        !already_running
    }

    /// Runs a root-aware, mount-safe, cancellable library scan and reconciliation.
    ///
    /// Concurrency & Coalescing Contract (LC-DEF-04):
    /// - If idle, caller becomes the single active leader and executes pass 1.
    /// - If a scan is already running, callers register their roots in `pending_roots`,
    ///   mark `pending_rerun = true`, and wait on `Notify` for `target_gen = current_gen + 1`.
    /// - The active leader executes AT MOST ONE coalesced follow-up pass covering all pending
    ///   roots, publishes the result, and wakes all waiters — waiters return directly without
    ///   triggering a redundant extra scan.
    pub async fn run_library_scan(
        &self,
        db: &SqlitePool,
        music_paths: &[PathBuf],
        cancel: CancellationToken,
        tx: Option<&broadcast::Sender<String>>,
        job_id: Option<&str>,
    ) -> Result<ScanOutcome, String> {
        if cancel.is_cancelled() {
            return Ok(ScanOutcome {
                scanned: 0,
                saved: 0,
                skipped_unavailable_roots: 0,
                cancelled: true,
            });
        }

        let mut gen_rx = self.gen_tx.subscribe();
        let mut requested_target_gen: Option<u64> = None;

        loop {
            let become_leader: Option<(u64, Vec<PathBuf>)> = {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(target) = requested_target_gen {
                    // SD03 (§4.3): Return ONLY a generation >= target that actually covered ALL
                    // of this caller's requested roots (never return an unrelated generation outcome!).
                    if let Some((_, _, res)) = st.gen_outcomes.iter().rev().find(|(g, roots, _)| {
                        *g >= target && music_paths.iter().all(|p| roots.contains(p))
                    }) {
                        return res.clone();
                    }
                    // If the active leader finished/cancelled without covering our roots, re-arm!
                    if !st.running {
                        requested_target_gen = None;
                    }
                }
                if !st.running {
                    st.running = true;
                    st.current_gen += 1;
                    let my_gen = st.current_gen;
                    // SD03 (§4.3): Preserve and merge any queued pending_roots from a cancelled/capped
                    // predecessor instead of clearing them!
                    let mut start_roots = music_paths.to_vec();
                    let inherited = std::mem::take(&mut st.pending_roots);
                    Self::merge_roots(&mut start_roots, &inherited);
                    st.pending_rerun = false;
                    self.scanning.store(true, Ordering::SeqCst);
                    Some((my_gen, start_roots))
                } else {
                    if requested_target_gen.is_none() {
                        Self::merge_roots(&mut st.pending_roots, music_paths);
                        st.pending_rerun = true;
                        requested_target_gen = Some(st.current_gen + 1);
                    }
                    // Snapshot current watch value before dropping lock so we never miss a send!
                    let _ = *gen_rx.borrow_and_update();
                    None
                }
            };

            if let Some((my_gen, start_roots)) = become_leader {
                // RAII guard guarantees `scanning=false`, `running=false`, and waiter wakeup on drop/cancel/panic.
                let _guard = ActiveScanGuard {
                    scanning: self.scanning.clone(),
                    state: self.state.clone(),
                    gen_tx: self.gen_tx.clone(),
                };
                return self
                    .run_leader_loop(db, &start_roots, cancel, tx, job_id, my_gen)
                    .await;
            }

            // Wait cleanly for watch notification without lost wakeups.
            tokio::select! {
                _ = cancel.cancelled() => {
                    return Ok(ScanOutcome {
                        scanned: 0,
                        saved: 0,
                        skipped_unavailable_roots: 0,
                        cancelled: true,
                    });
                }
                changed = gen_rx.changed() => {
                    if changed.is_err() {
                        return Err("scan coordinator closed".to_string());
                    }
                }
            }
        }
    }

    async fn run_leader_loop(
        &self,
        db: &SqlitePool,
        initial_paths: &[PathBuf],
        cancel: CancellationToken,
        tx: Option<&broadcast::Sender<String>>,
        job_id: Option<&str>,
        mut active_gen: u64,
    ) -> Result<ScanOutcome, String> {
        const MAX_BURST_PASSES: u8 = 8;
        let mut current_paths = initial_paths.to_vec();
        let mut pass = 0u8;
        let mut last_result: Result<ScanOutcome, String>;

        loop {
            pass += 1;
            let res = self
                .execute_single_pass(db, &current_paths, &cancel, tx, job_id)
                .await;

            let completed_val = active_gen;
            let mut follow_up: Option<Vec<PathBuf>> = None;
            let notify_val = {
                let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
                st.total_passes_executed += 1;
                st.completed_gen = completed_val;
                st.last_outcome = Some(res.clone());
                let pass_cancelled = matches!(&res, Ok(o) if o.cancelled);
                if !pass_cancelled {
                    st.gen_outcomes
                        .push((completed_val, current_paths.clone(), res.clone()));
                    if st.gen_outcomes.len() > 16 {
                        let excess = st.gen_outcomes.len() - 16;
                        st.gen_outcomes.drain(0..excess);
                    }
                }

                if st.pending_rerun && !cancel.is_cancelled() && pass < MAX_BURST_PASSES {
                    let next_roots = std::mem::take(&mut st.pending_roots);
                    st.pending_rerun = false;
                    st.current_gen += 1;
                    active_gen = st.current_gen;
                    follow_up = Some(if next_roots.is_empty() {
                        initial_paths.to_vec()
                    } else {
                        next_roots
                    });
                }
                st.notify_seq = st.notify_seq.wrapping_add(1);
                st.notify_seq
            };
            let _ = self.gen_tx.send(notify_val);
            last_result = res;

            match follow_up {
                Some(roots) => current_paths = roots,
                None => break,
            }
        }

        last_result
    }

    async fn execute_single_pass(
        &self,
        db: &SqlitePool,
        music_paths: &[PathBuf],
        cancel: &CancellationToken,
        tx: Option<&broadcast::Sender<String>>,
        job_id: Option<&str>,
    ) -> Result<ScanOutcome, String> {
        if cancel.is_cancelled() {
            return Ok(ScanOutcome {
                scanned: 0,
                saved: 0,
                skipped_unavailable_roots: 0,
                cancelled: true,
            });
        }

        if let Some(sender) = tx {
            let _ = sender.send(r#"{"type":"scan_start"}"#.to_string());
        }

        let mut total_scanned = 0usize;
        let mut total_saved = 0usize;
        let mut skipped_unavailable = 0usize;

        for (index, root) in music_paths.iter().enumerate() {
            if cancel.is_cancelled() {
                return Ok(ScanOutcome {
                    scanned: total_scanned,
                    saved: total_saved,
                    skipped_unavailable_roots: skipped_unavailable,
                    cancelled: true,
                });
            }

            // Probe mount availability BEFORE scanning; never delete tracks for missing/unmounted roots!
            let probe_path = root.clone();
            let available = tokio::task::spawn_blocking(move || {
                let meta = std::fs::metadata(&probe_path).map_err(|e| e.to_string())?;
                if !meta.is_dir() {
                    return Err("music root is not a directory".to_string());
                }
                std::fs::read_dir(&probe_path)
                    .map(|_| ())
                    .map_err(|e| e.to_string())
            })
            .await
            .map_err(|e| format!("mount probe join error: {e}"))?;

            if let Err(err) = available {
                let _ = michi_db::update_mount_state(
                    db,
                    &root.display().to_string(),
                    "unavailable",
                    &err,
                )
                .await;
                tracing::warn!(
                    path = %root.display(),
                    error = %err,
                    "scan coordinator skipped unavailable mount (preserving existing catalog rows)"
                );
                skipped_unavailable += 1;
                continue;
            }

            let _ =
                michi_db::update_mount_state(db, &root.display().to_string(), "online", "").await;

            let scan_res = michi_scanner::scan_root_cancellable(root, cancel.clone()).await;
            match &scan_res {
                michi_scanner::ScanResult::Cancelled => {
                    return Ok(ScanOutcome {
                        scanned: total_scanned,
                        saved: total_saved,
                        skipped_unavailable_roots: skipped_unavailable,
                        cancelled: true,
                    });
                }
                michi_scanner::ScanResult::Unavailable(reason) => {
                    let _ = michi_db::update_mount_state(
                        db,
                        &root.display().to_string(),
                        "unavailable",
                        reason,
                    )
                    .await;
                    skipped_unavailable += 1;
                    continue;
                }
                michi_scanner::ScanResult::Partial { tracks, error } => {
                    // Partial scan is non-authoritative: upsert discovered tracks without deleting missing rows!
                    tracing::warn!(
                        path = %root.display(),
                        error = %error,
                        discovered = tracks.len(),
                        "partial scan detected; upserting discovered tracks without destructive reconcile"
                    );
                    if !tracks.is_empty() {
                        michi_db::upsert_tracks(db, tracks)
                            .await
                            .map_err(|e| format!("partial upsert error: {e}"))?;
                    }
                    total_scanned += tracks.len();
                    total_saved += tracks.len();
                }
                michi_scanner::ScanResult::Success(tracks) => {
                    if cancel.is_cancelled() {
                        return Ok(ScanOutcome {
                            scanned: total_scanned,
                            saved: total_saved,
                            skipped_unavailable_roots: skipped_unavailable,
                            cancelled: true,
                        });
                    }
                    let root_count = tracks.len();
                    michi_scanner::reconcile_root(db, root, &scan_res, cancel)
                        .await
                        .map_err(|e| format!("reconcile error: {e}"))?;
                    total_scanned += root_count;
                    total_saved += root_count;
                }
            }

            if let Some(jid) = job_id {
                let progress = (index + 1) as f64 / music_paths.len().max(1) as f64;
                let _ = michi_db::update_job_progress(db, jid, progress).await;
            }
        }

        self.last_scan_count
            .store(total_scanned as u64, Ordering::SeqCst);

        if let Some(sender) = tx {
            let _ = sender.send(format!(
                r#"{{"type":"scan_done","scanned":{total_scanned},"saved":{total_saved}}}"#
            ));
        }

        Ok(ScanOutcome {
            scanned: total_scanned,
            saved: total_saved,
            skipped_unavailable_roots: skipped_unavailable,
            cancelled: false,
        })
    }
}

/// OpenSubsonic `ScanTrigger` adapter backed strictly by `AppState.scan_coordinator`
/// (LC-DEF-04 / TC06). Respects disabled `scan` module and module cancellation token.
pub struct AppStateScanTrigger {
    state: crate::AppState,
}

impl AppStateScanTrigger {
    pub fn new(state: crate::AppState) -> Self {
        Self { state }
    }
}

impl michi_opensubsonic::routes::ScanTrigger for AppStateScanTrigger {
    fn trigger_scan(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<bool, String>> + Send + '_>>
    {
        Box::pin(async move {
            if self.state.disabled_modules.read().await.contains("scan") {
                return Err("scan module is disabled".to_string());
            }
            let cancel = self
                .state
                .module_tokens
                .read()
                .await
                .get("scan")
                .cloned()
                .unwrap_or_default();
            if cancel.is_cancelled() {
                return Err("scan module is currently cancelled".to_string());
            }
            let started = self.state.scan_coordinator.trigger_background_scan(
                self.state.db.clone(),
                self.state.config.music_paths.clone(),
                cancel,
                Some(self.state.tx.clone()),
            );
            Ok(started)
        })
    }
}
