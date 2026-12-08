# K22-R4 Catalog Scale & Keyset Pagination Benchmark Report (`R4-B01` / `R4-B02`)

## 1. Architecture Summary

- **Migration 060 (`crates/michi-db/src/r4_hardening.rs`)**:
  - Adds non-null `VIRTUAL` generated sort columns (`sort_artist`, `sort_album`, `sort_disc`, `sort_track`, `sort_title` on `tracks`; `sort_title`, `sort_artist` on `catalog_albums`).
  - Creates composite B-Tree indexes `idx_tracks_keyset_r4`, `idx_tracks_album_keyset_r4`, and `idx_catalog_albums_keyset_r4`.
- **Single-Snapshot Atomic Revision + Seek (`crates/michi-api/src/routes/v1/tracks.rs`)**:
  - Canonical `next_cursor_token` (`cur2_<base64url_payload>.<base64url_hmac_sha256>`) is authenticated using a dedicated server-local 32-byte key (`<config_path>/cursor_hmac.key`, `0600` perms, strictly isolated from Home/Link Ed25519 keys) via constant-time `ring::hmac::HMAC_SHA256`.
  - Revision check (`catalog_seq` + `total`) and B-Tree keyset seek (`WHERE (...) > (...) LIMIT page+1`) run inside ONE single SQLite read transaction (`BEGIN DEFERRED`), eliminating `R3-DEF-04` (`LIMIT OFFSET`) and `R3-DEF-05` (two-query revision drift + unsigned `cur1_*`).
  - Legacy numeric `cursor`/`offset`/`page` (`next_cursor: i64 | null`) and `X-Michi-Pagination-Truncated: true` are preserved for backward compatibility.

## 2. Verified `EXPLAIN QUERY PLAN`

- **Tracks**: `SEARCH tracks USING INDEX idx_tracks_keyset_r4 ((sort_artist,sort_album,sort_disc,sort_track,sort_title,id)>(?,?,?,?,?,?))`
- **Albums**: `SEARCH catalog_albums USING INDEX idx_catalog_albums_keyset_r4 ((sort_title,sort_artist,album_id)>(?,?,?))`

## 3. Real 100,000-Track Deep-Page Benchmark (`catalog_scale_100k_r4.json`)

Measured against a real 100,000-track SQLite WAL database (`page_size = 50`, `25` samples per zone):

| Catalog Zone | Row Position | p50 Latency | p95 Latency | p99 Latency | Complexity |
|---|---:|---:|---:|---:|---|
| Start Page | `0` | `1.185 ms` (`1185 us`) | `1.713 ms` (`1713 us`) | `1.760 ms` (`1760 us`) | `O(log N)` |
| Middle Page | `50,000` | `1.229 ms` (`1229 us`) | `1.424 ms` (`1424 us`) | `1.434 ms` (`1434 us`) | `O(log N)` |
| Deep Tail Page | `99,900` | `1.125 ms` (`1125 us`) | `1.281 ms` (`1281 us`) | `1.426 ms` (`1426 us`) | `O(log N)` |

Deep-tail latency at row 99,900 is statistically identical to row 0 (~1.2 ms), proving genuine B-Tree keyset seek scaling with zero linear `OFFSET` degradation.

## 4. Verification Evidence

- Evidence JSON: [`target/release-evidence/k22-r4/catalog_scale_100k_r4.json`](file:///home/cristian/michi-micro-server/target/release-evidence/k22-r4/catalog_scale_100k_r4.json)
- Tests: `k22_r4_gate_g2_g3_tests::test_r4_b01_b02_keyset_hmac_cursors_atomic_snapshot_and_100k_deep_page_benchmark` and `k22_r3_catalog_scale_tests` (2/2).
