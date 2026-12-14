//! Unified root-aware library scan coordinator (LC-19).
//!
//! Single authoritative scan coordinator shared by:
//! - Legacy `POST /api/library/scan`
//! - V1 `POST /api/v1/library/scan`
//! - Background job worker (`kind == "scan"`)
//! - OpenSubsonic `ScanStatusProvider` (`scanning` + `last_scan_count` shared atomics)
//!
//! Guarantees:
//! - Mount-availability probe (`read_dir`) per root BEFORE scanning; missing/offline mounts
//!   are recorded in `mount_guard` and skipped WITHOUT deleting existing catalog tracks.
//! - Serialized single-flight execution with `pending_rerun` coalescing so overlapping triggers
//!   do not stomp each other or lose incremental changes.
//! - Real `CancellationToken` propagation into `michi_scanner::scan_root_cancellable` and
//!   `michi_scanner::reconcile_root`.

use sqlx::SqlitePool;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use tokio::sync::{broadcast, Mutex};
use tokio_util::sync::CancellationToken;

#[derive(Debug, Clone)]
pub struct ScanOutcome {
    pub scanned: usize,
    pub saved: usize,
    pub skipped_unavailable_roots: usize,
    pub cancelled: bool,
}

#[derive(Debug)]
pub struct ScanCoordinator {
    scanning: Arc<AtomicBool>,
    last_scan_count: Arc<AtomicU64>,
    pending_rerun: Arc<AtomicBool>,
    scan_lock: Arc<Mutex<()>>,
}

impl Default for ScanCoordinator {
    fn default() -> Self {
        Self::new()
    }
}

impl ScanCoordinator {
    pub fn new() -> Self {
        Self {
            scanning: Arc::new(AtomicBool::new(false)),
            last_scan_count: Arc::new(AtomicU64::new(0)),
            pending_rerun: Arc::new(AtomicBool::new(false)),
            scan_lock: Arc::new(Mutex::new(())),
        }
    }

    pub fn is_scanning(&self) -> bool {
        self.scanning.load(Ordering::SeqCst)
    }

    pub fn last_scan_count(&self) -> u64 {
        self.last_scan_count.load(Ordering::SeqCst)
    }

    /// Returns shared atomic handles for OpenSubsonic `ScanStatusProvider` parity.
    pub fn status_handles(&self) -> (Arc<AtomicBool>, Arc<AtomicU64>) {
        (self.scanning.clone(), self.last_scan_count.clone())
    }

    /// Runs a root-aware, mount-safe, cancellable library scan and reconciliation.
    /// Overlapping callers coalesce cleanly behind `scan_lock`.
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

        // Signal coalescing if another scan is already holding the lock
        let _guard = match self.scan_lock.try_lock() {
            Ok(g) => g,
            Err(_) => {
                self.pending_rerun.store(true, Ordering::SeqCst);
                self.scan_lock.lock().await
            }
        };

        self.scanning.store(true, Ordering::SeqCst);
        let outcome = self
            .run_locked_scan(db, music_paths, cancel, tx, job_id)
            .await;
        self.scanning.store(false, Ordering::SeqCst);
        outcome
    }

    async fn run_locked_scan(
        &self,
        db: &SqlitePool,
        music_paths: &[PathBuf],
        cancel: CancellationToken,
        tx: Option<&broadcast::Sender<String>>,
        job_id: Option<&str>,
    ) -> Result<ScanOutcome, String> {
        let mut total_scanned = 0usize;
        let mut total_saved = 0usize;
        let mut skipped_unavailable = 0usize;

        // Loop at most twice when a coalesced rerun was requested while scanning
        let mut pass = 0u8;
        loop {
            pass += 1;
            self.pending_rerun.store(false, Ordering::SeqCst);
            if cancel.is_cancelled() {
                return Ok(ScanOutcome {
                    scanned: total_scanned,
                    saved: total_saved,
                    skipped_unavailable_roots: skipped_unavailable,
                    cancelled: true,
                });
            }

            if let Some(sender) = tx {
                let _ = sender.send(r#"{"type":"scan_start"}"#.to_string());
            }

            total_scanned = 0;
            total_saved = 0;
            skipped_unavailable = 0;

            for (index, root) in music_paths.iter().enumerate() {
                if cancel.is_cancelled() {
                    return Ok(ScanOutcome {
                        scanned: total_scanned,
                        saved: total_saved,
                        skipped_unavailable_roots: skipped_unavailable,
                        cancelled: true,
                    });
                }

                // Probe mount availability BEFORE scanning; never delete tracks for missing mounts!
                let probe_path = root.clone();
                let available = tokio::task::spawn_blocking(move || {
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

                let _ = michi_db::update_mount_state(db, &root.display().to_string(), "online", "")
                    .await;

                let scan_res = michi_scanner::scan_root_cancellable(root, cancel.clone()).await;
                if matches!(scan_res, michi_scanner::ScanResult::Cancelled) || cancel.is_cancelled()
                {
                    return Ok(ScanOutcome {
                        scanned: total_scanned,
                        saved: total_saved,
                        skipped_unavailable_roots: skipped_unavailable,
                        cancelled: true,
                    });
                }

                let root_count = scan_res.tracks().len();
                michi_scanner::reconcile_root(db, root, &scan_res, &cancel)
                    .await
                    .map_err(|e| format!("reconcile error: {e}"))?;

                total_scanned += root_count;
                total_saved += root_count;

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

            if !self.pending_rerun.swap(false, Ordering::SeqCst) || pass >= 2 {
                break;
            }
        }

        Ok(ScanOutcome {
            scanned: total_scanned,
            saved: total_saved,
            skipped_unavailable_roots: skipped_unavailable,
            cancelled: false,
        })
    }
}
