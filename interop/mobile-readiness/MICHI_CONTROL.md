# Michi Control, Queue Coordinator & Home Roster (R1.5)

## 1. Playback Control (`POST /api/v1/playback/control`, R15-07 / MS-004 / ML-004)

Canonical field is **`command`**. Legacy alias `action` is accepted only if `command` is absent or identical (conflicting `command` + `action` returns `400 CONFLICTING_SELECTORS`). Unknown fields are strictly rejected (`#[serde(deny_unknown_fields)]`).

| Command | Canonical Params | Legacy Fallback | Validation & Behavior |
| --- | --- | --- | --- |
| `play` | Optional `track_id` (UUID), optional `position_ms` (`u64`) | None | With `track_id`: resolves track in SQLite, loads/syncs queue, and starts playback at `position_ms` (default `0`). Without `track_id`: starts/resumes current queue track. |
| `resume` | None | None | Explicit first-class resume command (no longer rejected). |
| `pause` | None | None | Pauses playback and freezes `position_ms`. |
| `toggle` | None | None | Toggles playing ↔ paused. |
| `stop` | None | None | Stops playback cleanly (`state: "stopped"`). |
| `next` / `previous` | None | None | Advances/rewinds queue serialized with `ActiveQueueCoordinator`. |
| `seek` | `position_ms` (`u64`) | Numeric `value` (`u64`) | Rejects missing value or conflicting `position_ms` + `value` (`400`). |
| `set_volume` | `volume` (integer `0..=100`) | `value` (integer `0..=100` or string `^(0|[1-9][0-9]?|100)$`) | Rejects leading zeros (`"00"`, `"01"`, `"075"`), floats, signs, whitespace, out-of-range, or conflicting `volume` + `value` (`400 INVALID_REQUEST`, engine volume unchanged). |
| `mute` | None | None | Records current non-zero volume in `previous_volume`, sets `muted: true` and `volume: 0`. Idempotent if already muted (preserves `previous_volume`). |
| `unmute` | None | None | Restores exact `previous_volume` (never silently jumping to `80` when prior volume is known) and sets `muted: false`. |
| `shuffle` | `enabled` (`bool`) | Boolean `value` | Optional toggle when omitted; rejects conflicting `enabled` + `value` (`400`). |
| `repeat` | `mode` (`"off" \| "one" \| "all"`) | String `value` (`off\|none\|one\|track\|all\|queue`) | Normalizes to `"off" \| "one" \| "all"`; rejects invalid modes or conflicting `mode` + `value` (`400`). |

Forbidden extra parameters for any command (e.g., `position_ms` on `pause`, `volume` on `next`) return `400 INVALID_REQUEST`.

## 2. Truthful Playback State (`GET /api/v1/playback/state`, R15-11)

- `state` and `lifecycle` faithfully reflect all 6 engine states: `"stopped"`, `"preparing"`, `"playing"`, `"paused"`, `"ended"`, `"error"` (idle engine reports `"stopped"`, never falsely `"paused"`).
- `track_id`, `current_track`, `duration_ms`, and `current_index` are explicitly `null` when no track is loaded (never fabricated defaults).
- `muted: bool`, `previous_volume: u8 | null`, `volume: u8` (`0..=100`).
- `server_boot_id` (UUID v4), `generation_id` (`u64`), `queue_id` (UUID), `queue_version` (`u64`), `current_item_id` (UUID | `null`).
- `shuffle` + `shuffle_enabled` (equal booleans), `repeat` + `repeat_mode` (equal canonical strings `"off" | "one" | "all"`).

## 3. Unified `ActiveQueueCoordinator` (`/api/v1/queue*`, R15-02..R15-06 / MS-002 / MS-003 / ML-003)

All active queue mutators and playback transitions (`POST /api/v1/queues`, `POST /api/v1/queue/items`, `PUT /api/v1/queue/reorder`, `DELETE /api/v1/queue/items/{id}`, `POST /api/v1/queue/jump`, `POST /api/v1/queue/transfer`, `POST /api/v1/queue/shuffle`, `POST /api/v1/queue/repeat`, `DELETE /api/v1/queue/{id}`, `POST /api/v1/queue/save`, `POST /api/v1/playback/control`, `POST /api/v1/playback/session`, `POST /api/v1/playback/restore`) serialize through `ActiveQueueCoordinator`. SQLite transactions are NEVER held across audio I/O or `PlaybackEngine` awaits.

### 3.1 Runtime Generation & Optimistic Concurrency Preconditions (R15-04)

- `server_boot_id` (UUID v4 generated once per process boot) is distinct from `michi_id`, `michi_home_id`, `server_id`, `queue_id`, `queue_version`, and `generation_id`.
- Optional preconditions accepted by queue mutators (`queue_id`, `expected_queue_version`, `server_boot_id` in JSON body for `POST`/`PUT` or query string for `DELETE`/reconcile):
  - Boot mismatch → **`409 SERVER_BOOT_MISMATCH`** (`details: { expected_server_boot_id, actual_server_boot_id }`).
  - Queue ID mismatch → **`409 QUEUE_ID_MISMATCH`** (`details: { expected_queue_id, actual_queue_id }`).
  - Version mismatch → **`409 QUEUE_VERSION_CONFLICT`** (`details: { expected_queue_version, actual_queue_version }`).

### 3.2 Atomic Jump by `queue_item_id` (`POST /api/v1/queue/jump`, R15-02 / MS-002)

- **Canonical**: `{ "queue_item_id": "<uuid>", "position_ms": 0, "queue_id": "...", "expected_queue_version": 5, "server_boot_id": "..." }`.
- **Legacy compatible**: `{ "index": 2, ... }`.
- **Conflict rejection**: Sending both `queue_item_id` AND `index` pointing to different items returns **`409 CONFLICTING_SELECTORS`**.
- **Missing item**: Unknown `queue_item_id` returns **`404 QUEUE_ITEM_NOT_FOUND`**.
- **Atomicity**: Uses single `PlaybackEngine::set_queue_and_jump` with internal rollback on sink/decoder failure (zero half-applied state; R15-06).
- **Duplicate safety**: Duplicate tracks in the queue have distinct `queue_item_id` UUIDs; jumping targets the exact instance.

### 3.3 Atomic Add Next & Insert After (`POST /api/v1/queue/items`, R15-03 / MS-003)

- Fields: `track_ids` (non-empty UUID array, duplicates preserved), `position` (`"end"` default | `"next"`), optional `after_item_id` (UUID), optional `queue_id`, `expected_queue_version`, `server_boot_id`.
- `position: "next"` inserts immediately after the currently playing item (and immediately after `play_order_pos` in active shuffle order!).
- `after_item_id` inserts immediately after that exact queue instance (works with duplicate tracks; returns `404 QUEUE_ITEM_NOT_FOUND` if missing; rejected with `400 CONFLICTING_SELECTORS` if combined with `position: "end"`).
- Response explicitly returns `added_item_ids: [uuid...]`, `added_items: [{ id, track_id, position }...]`, `queue_id`, `queue_version`, `server_boot_id`.

### 3.4 Repeat & Shuffle Canonical Responses (`POST /api/v1/queue/repeat`, `POST /api/v1/queue/shuffle`, R15-07)

- `POST /api/v1/queue/repeat` accepts `{ "mode": "off|one|all" }` (or `repeat_mode`; rejects conflicts) and ALWAYS emits equal canonical + alias fields: `{ "repeat_mode": "all", "repeat": "all", "mode": "all", "queue_version": ..., "server_boot_id": ... }`.
- `POST /api/v1/queue/shuffle` accepts `{ "enabled": true|false }` (or `shuffle`; rejects conflicts) and ALWAYS emits equal canonical + alias fields: `{ "shuffle_enabled": true, "shuffle": true, "enabled": true, "queue_version": ..., "server_boot_id": ... }`.

### 3.5 Delete Current Item & Failure Recovery (R15-05, R15-06)

- Deleting the currently playing `queue_item_id` preserves active playback order (`play_order` / shuffle permutation) without reordering surviving tracks.
- If `PlaybackEngine` fails during a mutation (`jump`, `transfer`, `reorder`, `delete`, `clear`), SQLite and engine state are atomically rolled back; if compensating rollback itself fails, coordinator enters fail-closed **`503 QUEUE_DEGRADED`** until explicit `POST /api/v1/queue/reconcile` (with `Content-Type: application/json`, body `{}`).

## 4. Canonical Home Device Roster (`GET /api/v1/home/roster`, R15-08 / ML-001 / ML-002)

Matches `vendor/michi-link/schemas/home-device-roster.schema.json` (`version: 1`) and Rust `michi_identity::HomeDeviceRosterDto` verbatim:
- Supported `device_type` enum aligned across enrollment, membership, and roster: `["mobile", "desktop", "player", "server", "stream"]`.
- Strict domain segregation: legacy receivers without a valid 43-char cryptographic `michi_id` are NEVER synthesized into `device_michi_id` using `receiver_id`.
- Offline receivers never leak stale `authenticated: true` without an active live session.
- Schema invariants:
  - `revoked == true` ⇒ `online == false`, `authenticated == false`, `membership_status == "revoked"`, `presence_state == "revoked"`, `status == "revoked"`.
  - `online == true` ⇒ `revoked == false`, `presence_state == "online"`, `status == "online"`.
- Fail-closed `503 REVOCATION_STORE_UNAVAILABLE` if SQLite revocation/member store is unavailable.
