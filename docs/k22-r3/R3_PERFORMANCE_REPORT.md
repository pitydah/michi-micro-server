# K22-R3 Performance and 100k Catalog Scale Report (R3-C01, R3-C02, R3-D05, R3-T129)

## 1. 100,000-Track / 5,000-Album Real SQLite Benchmark

Executed by `crates/michi-api/tests/k22_r3_catalog_scale_tests.rs` against a real SQLite database seeded with 100,000 tracks and 5,000 albums.  
Raw artifact: `target/release-evidence/k22-r3/catalog_scale_100k.json`

| Metric | Measured Value | Target / Invariant | Status |
|---|---|---|---|
| Dataset size | `100,000` tracks / `5,000` albums | >= 100k tracks | `PASS` |
| Synthetic DB seed duration | `7,290 ms` | One-time fixture seed | Recorded |
| `GET /api/v1/tracks` paged latencies (10 pages, ms) | `[9, 10, 13, 17, 20, 23, 25, 29, 36, 38]` | Sub-100ms paged reads | `PASS` |
| `GET /api/v1/tracks` paged p50 / p95 | `20 ms` (p50) / `38 ms` (p95) | Bounded O(log N) keyset | `PASS` |
| `GET /api/v1/albums` paged latencies (10 pages, ms) | `[4, 4, 4, 4, 4, 4, 4, 4, 4, 5]` | Indexed `catalog_albums` | `PASS` |
| `GET /api/v1/albums` paged p50 / p95 | `4 ms` (p50) / `5 ms` (p95) | Sub-25ms indexed | `PASS` |
| `GET /api/v1/albums/:id` detail latency | `3 ms` | Covering index lookup | `PASS` |
| `EXPLAIN QUERY PLAN` (album tracks) | `SEARCH tracks USING COVERING INDEX idx_tracks_album_id_order (album_id=?)` | Zero full table scan | `PASS` |
| Unbounded legacy `GET /api/v1/tracks` cap | `500` tracks + `X-Michi-Pagination-Truncated: true` | Explicit truncation truth | `PASS` |
| Bound opaque cursor tampering / stale revision | `400 INVALID_CURSOR` / `409 STALE_CURSOR` | Snapshot-consistent paging | `PASS` |

## 2. Static Asset HTTP Caching (`R3-D05`)

Verified in `crates/michi-api/tests/web_ui_integrity_tests.rs` (34/34 PASS) and live Docker strict-TLS smoke test:
- `crates/michi-api/src/static_files.rs` computes deterministic SHA-256 `ETag` headers for all embedded static assets (`index.html`, `styles.css`, `app.js`, SVG icons, `michi-hero-cat.webp`).
- Conditional requests sending matching `If-None-Match` return `304 Not Modified` with empty body and `Vary: Accept-Encoding`.
- Artwork endpoints (`crates/michi-api/src/routes/artwork.rs`) emit `Vary: Authorization` on both `200 OK` and `304 Not Modified` to prevent cross-principal shared cache leakage while preserving conditional revalidation.
