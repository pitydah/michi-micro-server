# Michi Hub Server (MSH) Execution State

- Base Certified HEAD: `00fd9faa925bf826a2d98bd132f8c748203f8ef0`
- Gates Completed:
  - `G0` (`5b502c0`): Baseline contract/permission audit (`MSV-F01..F14`).
  - `G1` (`20a2dcf`): Migration 056, `AuthenticatedPrincipal`, 20 scopes, 5 presets, default-deny ACL, `POST /api/v1/policy/lan` auth + fail-closed `ConnectInfo`, `/api/v1/access/me`, `/api/v1/admin/access/*`.
  - `G2` (`ec4e73c`): Migration 057, bounded catalog pagination, `/api/v1/albums` (`alb_<16hex>`), `/api/v1/search` (`tracks`+`results`), artwork SHA-256 ETag/MIME/10MiB/nosniff, sanitized versioned playlists with `409 PLAYLIST_VERSION_CONFLICT` and Mobile `POST` compat.
  - `G3` (`b9ae8ff`): Read-only `GET /api/v1/playback/state`, `signal_truth`, `Idempotency-Key`/`operation_id` receipts (`409 IDEMPOTENCY_KEY_CONFLICT`), reliable scoped SSE with `pending_lag` + targeted single-principal revocation termination.
  - `G4` (`f4b3c3b`): Migration 058, AirCat pull defense-in-depth `aircat:pull`, durable AirCat push state machine (`PROPOSED -> PUBLISHED | IMPORT_PENDING`), streaming SHA-256, staging quota, revocation fencing, honest `202 Accepted` `IMPORT_PENDING` (`MUSIC_ROOT_READ_ONLY`) under `/music:ro`.
  - `G5` (`8d347b8`, `2c4e0d1`): Sync principal ownership isolation (`403 SESSION_OWNER_MISMATCH`), `/api/v1/activity/my`, `/api/v1/hub/summary`, whitelisted CAS `/api/v1/settings/safe` (`403 FIELD_NOT_DELEGATABLE`, `409 SETTINGS_REVISION_CONFLICT`), rustfmt + clippy `-D warnings` clean.
  - `G6`: CI integration + AMD64 Docker strict-TLS `/music:ro` staging smoke test (`V44`, `V45`).
