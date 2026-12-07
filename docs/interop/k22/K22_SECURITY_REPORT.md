# K22 Security & Fail-Closed Hardening Report (I09 / MSH Security / V42)

- Scope: `michi-micro-server` K22-R2 (`main`)
- Audit Coverage: Granular ACL (`MSH01`/`MSH02`), Network/Proxy Fail-Closed Policy (`V08`), Catalog/Playlist Hygiene (`MSH03`/`MSH04`), SSE Isolation & Revocation (`MSH06`), AirCat Pull/Push Security (`MSH07`/`MSH08`), Safe Delegated Settings (`MSH10`), Boundary Telemetry Secret Hygiene (`I02`/`V42`).

## 1. Security Controls Implemented and Verified

1. **Default-Deny Granular ACL (`crates/michi-api/src/access.rs`, `auth.rs`, Migration 056):**
   - Every authenticated request resolves a typed `AuthenticatedPrincipal` (`AdminSession`, `HomeSession`, `DeviceToken`, `ApiKey`) and evaluates `route_policy_for(method, path)` against 20 canonical `AccessScope` values.
   - Any unmatched protected route defaults to `AdminOnly` (default-deny).
   - Corrupt or unavailable SQLite ACL state fails closed with `503 ACL_STORE_UNAVAILABLE` / `503 ACL_STORE_CORRUPT` (never silently falls back to allow).
   - Revoked grants immediately return `403 GRANT_REVOKED` on HTTP and terminate the targeted principal's active SSE stream without dropping unrelated principals.
2. **Elimination of Implicit Loopback Bypass (`V08`):**
   - Moved `POST /api/v1/policy/lan` out of `v1_public_routes()` into `v1_link_routes_with_auth` requiring `AdminOnly`.
   - Hardened `lan_policy_handler` (`modules.rs`) and `enforce_sync_network_policy` (`sync.rs`) to fail closed when `ConnectInfo<SocketAddr>` is missing or `X-Forwarded-For` comes from an untrusted proxy. Removed implicit `127.0.0.1` production fallback.
3. **Host Path Leakage Eliminated (`MSH04` / `V17`):**
   - Playlist track DTOs and M3U exports (`routes/v1/playlists.rs`) return strictly sanitized metadata (`entry_id`, `position`, `id`, `title`, `artist`, `album`, `duration_ms`) with ZERO host filesystem `file_path`.
4. **Artwork Hardening (`MSH03` / `V16`):**
   - Strict MIME allowlist (`image/jpeg`, `image/png`, `image/webp`, `image/gif`), 10 MiB hard cap, strong SHA-256 `ETag`, `X-Content-Type-Options: nosniff`.
5. **AirCat Pull Anti-Bypass & Push Hardening (`MSH07`/`MSH08` / `V28`–`V36`):**
   - Defense-in-depth `AccessScope::AircatPull` enforcement in `stream.rs::download_handler`.
   - AirCat Push staging derives owner exclusively from `AuthenticatedPrincipal`, rejects path traversal/symlinks/disallowed extensions, enforces streaming SHA-256 verification and staging quota, fences live revocation before commit, and refuses to lie about `/music:ro` (returns `202 Accepted` `IMPORT_PENDING` with `MUSIC_ROOT_READ_ONLY`).
   - `content_type_middleware` (`michi-security`) permits `application/octet-stream` ONLY on `/api/v1/aircat/push/*/upload` while preserving strict `application/json` on all other mutating routes.
6. **Delegatable Settings Whitelist (`MSH10` / `V41`):**
   - `PUT /api/v1/settings/safe` accepts ONLY explicitly whitelisted non-security fields and rejects attempts to modify TLS, auth, proxy, network, or secret settings with `403 FIELD_NOT_DELEGATABLE`, guarded by CAS revision (`409 SETTINGS_REVISION_CONFLICT`).
7. **Zero-Secret Telemetry Hygiene (`I02` / `V42`):**
   - Removed raw `X-Michi-Device-Id`, `device_name`, and `session_id` logging from `pair.rs` (replaced with `pseudonymize_boundary_id` -> `id#<8hex>`).
   - Verified via `crates/michi-api/tests/k22_interop_boundary_telemetry_tests.rs` that sentinel secrets injected into headers, PINs, bearer tokens, device names, and IDs NEVER appear in any captured `tracing` event across rejection paths.

## 2. Residual Security Risks & Out-of-Scope Boundaries

- Physical LAN TLS / CA pinning and real Android keystore persistence remain unverified until `H20` physical testing completes.
- `michi-music-mobile` and frozen submodules (`vendor/michi-link`, `vendor/michi-music-stream`) were audited read-only and not modified.
