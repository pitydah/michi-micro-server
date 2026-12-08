# K22-R3 AirCat Push Security and Durability Report (R3-A03, R3-A04, R3-A05)

## 1. Root Causes Fixed

K22-R3 remediates DEF-03, DEF-04, DEF-05, DEF-06, ADV-04, and ADV-11 across `crates/michi-api/src/routes/aircat_push.rs`, `crates/michi-db/src/r3_durability.rs`, `crates/michi-security/src/lib.rs`, and `apps/michi-server/src/main.rs`:

1. **Atomic Admission, Quotas, Disk Headroom, and Privacy-Safe Dedupe (`R3-A03`)**
   - Session admission runs inside SQLite `BEGIN IMMEDIATE` (`admit_aircat_push_session_atomic`), enforcing:
     - Active session cap per principal and globally.
     - Single-file size ceiling and aggregate pending-byte quota.
     - Filesystem free-space margin check (`statvfs`) prior to admission and chunk write.
   - Deduplication NEVER leaks whether another user/principal owns a matching SHA-256 hash before authorization and never discloses filesystem paths.

2. **Real Resumable Chunk Transport (`R3-A04`)**
   - Endpoint: `PUT /api/v1/aircat/push/:session_id/chunks/:offset` (`Content-Type: application/octet-stream`, explicitly permitted in `michi-security::content_type_middleware` alongside `/upload`).
   - Enforces exact byte offset bounds, chunk SHA-256 / aggregate digest verification, principal ownership, and persistent chunk ledger in `aircat_push_chunks` so interrupted uploads resume safely across restarts without re-uploading committed chunks.
   - Staging uses `.part_<safe_filename>` preserving the validated audio extension so `lofty` container parsing inspects real file bytes cleanly without leaving half-written artifacts visible to library scans.

3. **Real Audio Container Validation and Zero-Overwrite Publication (`R3-A04`)**
   - Rejects spoofed MIME headers or magic-byte-only fakes (e.g., PNG/ELF/shell scripts/truncated bytes renamed `.flac` or `.wav`) using `infer` plus `lofty::read_from_path` metadata/container validation (`415 INVALID_AUDIO_CONTENT`).
   - Path traversal, null bytes, symlink escapes, and hidden dotfiles are rejected fail-closed (`400 INVALID_FILENAME` / `403`).
   - Atomic publication uses zero-overwrite `std::fs::hard_link` (never `rename` over an existing file), followed by file and parent directory `fsync` and cleanup of the staging `.part_*` file. If target exists, collision-safe suffixing is applied without ever overwriting or modifying any existing audio file on disk.

4. **Durable Commit Journal, Read-Only `/music:ro` Handling, and Explicit Retry (`R3-A05`)**
   - Durable journal table: `aircat_push_journal` tracking phases `INTENT -> PUBLISHED_FILE -> INDEXED` (or `IMPORT_PENDING`).
   - Startup reconciliation (`reconcile_aircat_push_on_startup`) resumes interrupted `PUBLISHED_FILE` entries to `INDEXED`, cleans orphaned staging `.part_*` files on expired/abandoned `INTENT` entries, and never silently deletes published audio files.
   - Read-only root behavior (e.g., ZimaOS `/music:ro`):
     - Commit never silently fails or claims indexed when the music root is read-only.
     - Returns explicit `202 Accepted` with `status: "IMPORT_PENDING"`, `index_state: "IMPORT_PENDING"`, and reason `MUSIC_ROOT_READ_ONLY`, keeping the validated payload safely staged in the writable staging directory.
     - Operators may configure an authorized writable import root (`MICHI_AIRCAT_IMPORT_ROOT`, inspectable via admin-only `GET /api/v1/admin/aircat/roots`).
     - Clients/admins may explicitly trigger `POST /api/v1/aircat/push/:session_id/retry` once a writable authorized root is available, publishing atomically (`hard_link` + `fsync`) and indexing into SQLite (`200 OK`, `status: "PUBLISHED"`, `index_state: "INDEXED"`).

## 2. Security and Integrity Invariants Verified

| Invariant | Negative Control / Test Proof |
|---|---|
| Fake audio payload (`fake.flac` with non-audio bytes) rejected | `415 INVALID_AUDIO_CONTENT`; staging file removed; zero files created in music root |
| Existing track file never overwritten on name collision | Pre-existing target byte-identical (`SHA-256` unchanged); new upload published under collision-safe name |
| Read-only `/music:ro` mount never drops payload or fakes `INDEXED` | `202 IMPORT_PENDING` (`MUSIC_ROOT_READ_ONLY`); explicit retry against writable authorized root succeeds (`200 PUBLISHED`, `INDEXED`) |
| Concurrent quota bypass attempt | Atomic `BEGIN IMMEDIATE` admission rejects excess sessions with `429` / `413` |
| Resumable chunk offset out-of-bounds or wrong principal | Rejected fail-closed (`400` / `403` / `409`) |
| Crash after `PUBLISHED_FILE` before DB index | Startup journal reconciliation completes indexing without duplicating or deleting the file |
