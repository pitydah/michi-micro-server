# Michi Micro Server R1.7.3.1 — Mobile LOTE 07 / 07.1 Compatibility Matrix (`S731-05`, `S731-06`, `S731-14`)

- **Micro Server Series:** `R1.7.3.1` (`fix/r173-pairing-recovery`)
- **Normative Michi Link Pin:** `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)
- **Audited Mobile Baseline (Read-Only):** `pitydah/michi-music-mobile` @ `b49b2b48e5fb40a025e93561e71e753d66cb6ec1` (PR #33, LOTE 07)
- **Server-Produced Fixtures:**
  - `docs/interop/fixtures/r1731_home_qr_fixture.json`
  - `docs/interop/fixtures/r1731_legacy_qr_fixture.json`
  - `docs/interop/fixtures/r1731_server_info_fixture.json`

---

## 1. Strict Taxonomy of All 6 Pairing & Trust Mechanisms (`S731-05`)

| # | Mechanism | Purpose & Endpoints | Transport & Auth | Grants Home / AirCat? | Priority on Home-Capable Micro |
|---|---|---|---|---|---|
| 1 | **QR Home (`michi.aircat.home.enrollment.v1`)** | Admin generates JSON (`GET /api/v1/aircat/enrollment-qr`) + server-verified SVG (`POST /api/v1/aircat/enrollment-qr/svg`); Mobile scans exact 10 camelCase fields (`ignoreUnknownKeys = false`), validates Home authority + TLS SPKI pin, then executes challenge/request/approve. | Verified HTTPS + Admin session (`403 TLS_REQUIRED` / `503 TLS_NOT_CONFIGURED`) | **YES** (after explicit PoP + admin approval) | **PRIMARY (Mandatory priority whenever `michi_home_id` & `home_tls_spki_pinned` are active)** |
| 2 | **Home Membership Enrollment** | `POST /api/v1/home/enrollment/challenge` → `POST /api/v1/home/enrollment/request` → Admin `POST /api/v1/home/enrollment/:id/approve` (or `/reject`) → `GET /api/v1/home/enrollment/:id/status` with `X-Michi-Enrollment-Claim`. | Verified HTTPS + Ed25519 PoP + Admin approval | **YES** (durable SQLite `home_memberships`) | **PRIMARY** |
| 3 | **Authenticated Home Session (`michi_home_...`)** | Mutual Ed25519 challenge-response (`POST /api/v1/auth/challenge` → `POST /api/v1/auth/session`). Required for `/api/v1/aircat/manifest`, `/authorize`, `/download/*`, `/aircat/status`. | Verified HTTPS + SPKI pin | **YES** | **PRIMARY** |
| 4 | **Canonical Link Pairing (`michi://pair`)** | Canonical Michi Link QR URI (`QrPairingParser` on Mobile). | Michi Link v1 contract | **NO** (Link device scope only) | Secondary (non-Home devices) |
| 5 | **Numeric `SERVER_CODE` PIN** | Unauthenticated `POST /api/v1/pair/start` (Ed25519 challenge + replay guard) → Admin views PIN over HTTPS (`GET /api/v1/pair/sessions`) or cancels (`POST /api/v1/pair/sessions/:id/cancel`) → Client `POST /api/v1/pair/confirm`. | Admin PIN display strictly HTTPS; issues `TokenType::Device` (`playback`, `queue`, `library_read`, `settings: false`) | **NEVER** (rejected `403 HOME_SESSION_REQUIRED` on all AirCat/Home routes) | **Explicitly delimited legacy/secondary — NEVER auto-fallback for Home** |
| 6 | **Legacy QR (`legacy_server_code_v1`)** | Admin `POST /api/v1/pair/qr` → SVG `GET /api/v1/pair/qr/:uuid/svg` containing `{"michi":"v1","url":"<origin>","code":"<uuid>"}` → Client `POST /api/v1/pair/qr/:uuid/claim` (origin-bound, single-use, 5-min expiry). | Admin generation + public single-use claim; issues `TokenType::Device` | **NEVER** (`grants_home_or_aircat: false`, rejected `403 HOME_SESSION_REQUIRED` on AirCat/Home) | **Explicitly demarcated LEGACY only** |

---

## 2. Exact Alignment with Audited Mobile LOTE 07 Code (`b49b2b48`)

Audited directly (read-only) against `michi-link-client/.../PairingQrClassifier.kt` and `SyncViewModel.kt`:

| Area | Micro Server R1.7.3.1 Reality | Mobile LOTE 07 (`b49b2b48`) Reality | Status & Action for LOTE 07.1 |
|---|---|---|---|
| **Home Priority (`SyncViewModel`)** | Announces `michi_home_id`, `tls_ready: true`, `tls_port: 19443`, `features.home_tls_spki_pinned: true`, `features.aircat_original_v1: true`. | `preparePairingDetailed` prioritizes **Michi Home** whenever `michi_home_id` is non-empty / `home_tls_spki_pinned` is true; NEVER forces PIN dialog on Home-capable Micro. | **ALIGNED (PASS)** |
| **Home Enrollment QR JSON** | Exact 10 camelCase fields (`type`, `homeId`, `authorityMichiId`, `authorityPublicKeyBase64Url`, `sourceMichiId`, `pinnedBaseUrl`, `tlsSpkiSha256`, `nonceBase64Url`, `issuedAtMillis`, `expiresAtMillis`), server-issued nonce provenance verified on `/enrollment-qr/svg`, `zbarimg`-decoded in Playwright E2E. | `PairingQrClassifier` classifies `type == "michi.aircat.home.enrollment.v1"` → `HomeEnrollment`; `AirCatTrustedEnrollmentPolicy` parses with `Json { ignoreUnknownKeys = false }`. | **ALIGNED (PASS)** |
| **Legacy QR SVG Payload (`S731-06`)** | Emits exact normative legacy JSON `{"michi":"v1","url":"https://<host>:<port>","code":"<uuid>"}` (no third format invented; origin-bound, 5-min TTL, single-use claim). | `PairingQrClassifier.kt` (`b49b2b48`) checks `obj["type"]`, accepting `"legacy_server_code_v1"` or raw UUID — currently returns `Invalid("Tipo de QR no soportado: desconocido.")` for `{"michi":"v1","url":...,"code":...}`. | **KNOWN DELTA FOR OPENCODE LOTE 07.1** — fixture provided in `docs/interop/fixtures/r1731_legacy_qr_fixture.json`; Mobile should accept strictly `michi == "v1"` + valid `url` matching connected origin + UUID `code` ONLY for non-Home legacy flows. |
| **Public `POST /api/v1/pair/start`** | Public route (`v1_public_routes`), Ed25519 challenge + replay protection (`400 INVALID_REQUEST`), rate limits (IP/identity/source/global 64), 4 KiB body limit, delimited `TokenType::Device` permissions (never Home/AirCat). | LOTE 07 docs assumed R1.7.2 admin-only `pair/start`. On R1.7.3.1 it works unauthenticated for non-Home `SERVER_CODE` clients while Home-capable Micro still prioritizes Home QR. | **DOCUMENTED & HARMONIZED** |
| **Error Codes & Lifecycle** | `400 INVALID_REQUEST` (replay/bad challenge), `401 PAIRING_PIN_MISMATCH`, `403 PAIRING_KEY_MISMATCH` / `HOME_SESSION_REQUIRED` / `TLS_REQUIRED`, `404 PAIRING_NOT_FOUND` (cancelled/unknown), `409 PAIRING_ALREADY_CONSUMED` (duplicate confirm or cancel after confirm), `410 PAIRING_EXPIRED` / `ALREADY_USED`, `429 RATE_LIMITED` / `PAIRING_ATTEMPTS_EXCEEDED`, `503 TLS_NOT_CONFIGURED`. | Aligned with canonical `MichiLinkErrorCode` envelope `{ "error": { "code", "message", "details" } }`. | **ALIGNED (PASS)** |
| **Revocation (`S731-T20`)** | `POST /api/v1/devices/revoke` immediately invalidates `TokenType::Device`; `POST /api/v1/home/revocations` immediately invalidates Home sessions and aborts active AirCat downloads mid-stream. | Mobile drops session & shows re-enrollment state on `401`/`403 MEMBER_REVOKED`. | **ALIGNED (PASS)** |
| **TLS & CA Trust** | Real HTTPS on `:19443` with private lab CA (`CN=Michi Lab Root CA`, `ca.crt`) + RFC 7469 SPKI SHA-256 pin; `android_default_trust_compatible` stays truthfully `false` (no false positive). | Android requires CA trust anchor installed (or explicit debug/lab CA pin) + exact SPKI match from Home QR. | **ALIGNED (PASS)** |

---

## 3. Limitations & Physical Certification Boundary

- Cross-testing against a physical Android handset running APK LOTE 07.1 against live ZimaOS (`192.168.31.69`) is **`NOT_RUN`** in this automated environment (no physical phone attached and live ZimaOS is read-only/untouched).
- All server-side contracts, 10-field Kotlin parser constraints (`ignoreUnknownKeys = false`), real Chromium WebUI rendering, real `zbarimg` + `cv2` QR decoding, and authentic fixture exports are **VERIFIED PASS** in local lab tests.
