# K21 Development Bunker — Security & Hygiene Report

## Security Invariants Verified

1. **Zero Secrets in Logs & Events:**
   - All new K21 boundary logs (`target: "michi_pairing_boundary"` in `crates/michi-api/src/routes/v1/pair.rs` and `crates/michi-api/src/routes/v1/aircat.rs`) emit only `phase`, `route`, `status`, and 8-hex-char SHA-256 pseudonyms (`pseudonymize_boundary_id`).
   - Verified by unit test `k21_boundary_observability_tests::test_pseudonymize_boundary_id_is_deterministic_fixed_and_redacts_secrets` and E2E gate `K21-18`: zero PINs, zero `michi_home_*` tokens, zero device tokens, zero claim tokens, and zero `Authorization` headers appear in logs or SSE/WebSocket events.
2. **Strict Authority & Scope Isolation:**
   - PIN tokens (`SERVER_CODE`) NEVER grant Home membership or AirCat `/api/v1/aircat/*` access (verified `401/403` on real HTTPS backend).
   - Admin PIN session listing (`GET /api/v1/pair/sessions`) and Home enrollment management require authenticated admin + HTTPS transport; cleartext HTTP and non-admin callers fail closed.
   - Legacy QR pairing remains collapsed inside `<details id="qh-legacy-compat-details">` by default with explicit warnings across all 9 locales that it never grants Home or AirCat access.
3. **Transport & Release Hygiene:**
   - Docker staging smoke test uses strict CA pinning (`curl --cacert`), NEVER `curl -k` or insecure TLS flags.
   - `publish-zima.yml` remains `disabled_manually`; no GHCR push, no GitHub Release, and no `v*` tag creation occurred.
   - GitHub branch protection on `main` (`required_status_checks: ["ci-rust", "ci-release-gate"]`, `enforce_admins: true`) was respected strictly without `--admin`, without force-push, and without deleting branches.
4. **Asset & Zero-Emoji Canon:**
   - `michi-hero-cat.webp` SHA-256 unchanged (`e6f37d05ef747f5e1004cb14dc9b30e2c51b53d0ba0c0b1e3e63060a633b410d`).
   - 49 canonical Fluent SVG icons unchanged byte-for-byte.
   - 0 Unicode emoji characters and 0 CSS hex emoji escapes across `static/`, `webui-css/`, `webui-js/`, `docs/webui-k21/`, and `docs/interop/k21/`.
