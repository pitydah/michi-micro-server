# Michi Micro Server R1.7.3 — Test Evidence (`MS01`–`MS23`)

**Fecha:** 2026-11-29  
**Rama:** `fix/r173-pairing-recovery`  
**Contrato Michi Link:** `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)

---

## 1. Matriz de Regresión Obligatoria (`MS01`–`MS23`)

| ID | Caso Obligatorio | Suite / Comando | Resultado |
|---|---|---|---|
| **MS01** | Creación de sesión `POST /api/v1/pair/start` sin token previo (Ed25519 challenge) | `interop_r1_7_3_pairing_recovery_tests` + `test_r173_pairing_browser_e2e.py` | **PASS** |
| **MS02** | PIN asociado a sesión, dispositivo, identidad `michi_id`, IP y caducidad | `interop_r1_7_3_pairing_recovery_tests` + `test_r173_pairing_browser_e2e.py` | **PASS** |
| **MS03** | Política de visualización autorizada (HTTPS + Admin + `Cache-Control: no-store`) | `interop_r1_7_3_pairing_recovery_tests` + `test_r173_pairing_browser_e2e.py` | **PASS** |
| **MS04** | Ausencia de exposición pública del PIN (`/pair/start`, `/server/info`, `/discovery/status`, `/diagnostics`) | `interop_r1_7_3_pairing_recovery_tests` + `web_ui_integrity_tests` | **PASS** |
| **MS05** | Aislamiento de sesiones simultáneas + cancelación administrativa fail-closed | `interop_r1_7_3_pairing_recovery_tests` + `test_r173_pairing_browser_e2e.py` | **PASS** |
| **MS06** | Caducidad, consumo único (`409` en replay) y borrado del PIN de memoria tras confirmar | `interop_r1_7_3_pairing_recovery_tests` + `test_r173_pairing_browser_e2e.py` | **PASS** |
| **MS07** | Recolección de sesiones expiradas y cota estricta de memoria (`MAX_PAIRING_DISPLAY_ENTRIES = 64`) | `interop_r1_7_3_pairing_recovery_tests` | **PASS** |
| **MS08** | Generación QR administrativo Home sobre HTTPS + SVG local + rechazo de payloads forjados (`422`) | `interop_r1_7_3_pairing_recovery_tests` + `test_r173_pairing_browser_e2e.py` | **PASS** |
| **MS09** | Rechazo de generación no autenticada (`401`) y no-admin (`403`) | `interop_r1_7_3_pairing_recovery_tests` | **PASS** |
| **MS10** | Rechazo de generación por HTTP no autorizado (`403 TLS_REQUIRED`) y sin TLS (`503 TLS_NOT_CONFIGURED`) | `interop_r1_7_3_pairing_recovery_tests` | **PASS** |
| **MS11** | QR renderizado en Chromium (`#home-qr-img`, `blob:`, 0 CDN, 0 storage, 0 auto-regen al refrescar pendientes) | `tests/e2e/test_r173_pairing_browser_e2e.py` (Playwright) | **PASS** |
| **MS12** | Decodificación real de píxeles del QR (`zbarimg` + `cv2`) y validación estricta contra política Kotlin (`ignoreUnknownKeys=false`, 10 campos, BLAKE3, SPKI, ventana <= 600s) | `tests/e2e/test_r173_pairing_browser_e2e.py` | **PASS** |
| **MS13** | Recepción de solicitud Home (`/home/enrollment/challenge` + `/request` → `/pending`) | `interop_r1_7_3_pairing_recovery_tests` + `test_r173_pairing_browser_e2e.py` | **PASS** |
| **MS14** | Aprobación explícita desde WebUI (`Aprobar`) + emisión de membresía | `interop_r1_7_3_pairing_recovery_tests` + `test_r173_pairing_browser_e2e.py` | **PASS** |
| **MS15** | Rechazo explícito desde WebUI (`Rechazar`) sin emitir membresía | `interop_r1_7_3_pairing_recovery_tests` + `test_r173_pairing_browser_e2e.py` | **PASS** |
| **MS16** | Autenticación criptográfica mutua posterior (`/auth/challenge` → `/auth/session`) y acceso AirCat | `interop_r1_7_3_pairing_recovery_tests` + `test_r173_pairing_browser_e2e.py` | **PASS** |
| **MS17** | Revocación desde WebUI (`#michilink-home-roster-list`) y bloqueo inmediato de acceso | `interop_r1_7_3_pairing_recovery_tests` + `test_r173_pairing_browser_e2e.py` | **PASS** |
| **MS18** | Preservación de ML-006 presence ordering y `ScentStore` acotado | `interop_r1_7_2_lockdown_tests` (3/3) + `interop_r1_7_1_closure_tests` (2/2) | **PASS** |
| **MS19** | Discovery zero-config sin regresiones (Whisker + mDNS + PoP) | `interop_r1_6_discovery_cert_tests` (5/5) + `interop_r1_7_closure_cert_tests` (4/4) | **PASS** |
| **MS20** | Persistencia de identidad, SQLite, SPKI y credenciales tras actualizar Docker R1.7.2 → R1.7.3 | Smoke real contenedor Docker R1.7.2 → R1.7.3 (Fase S8/S9) | **PASS** *(verificado tras build canónico)* |
| **MS21** | Ausencia de filtración de secretos (PIN, claves privadas, tokens) en endpoints públicos/diagnósticos/QR | `interop_r1_7_3_pairing_recovery_tests` + `test_r173_pairing_browser_e2e.py` | **PASS** |
| **MS22** | Recuperación tras reinicio del contenedor R1.7.3 (`michi_id`/`michi_home_id` preservados, `server_boot_id` rotado) | Smoke real contenedor Docker R1.7.3 restart | **PASS** *(verificado tras build canónico)* |
| **MS23** | Compatibilidad del QR tradicional (`/api/v1/pair/qr`), demarcación legacy, bloqueo de acceso Home/AirCat y decodificación de píxeles con `zbarimg` | `interop_r1_7_3_pairing_recovery_tests` + `test_r173_pairing_browser_e2e.py` | **PASS** |

---

## 2. Suites de Calidad y Contratos Adicionales

- `cargo fmt --all -- --check`: **PASS**
- `cargo clippy --workspace --all-targets -- -D warnings`: **PASS (0 warnings)**
- `aircat_tests`: **11/11 PASS**
- `interop_r1_tests`, `interop_r1_3_tests`, `interop_r1_5_tests`, `interop_r1_6_discovery_cert_tests`, `interop_r1_7_1_closure_tests`, `interop_r1_7_2_lockdown_tests`, `interop_r1_7_3_pairing_recovery_tests`: **100% PASS**
- `web_ui_integrity_tests`: **34/34 PASS**
- `scripts/check_webui_action_contracts.py`: **88/88 acciones, 300 rutas Axum, 0 problemas, 192 claves i18n x 9 locales PASS**
- `tests/e2e/test_r173_pairing_browser_e2e.py` (Chromium + `zbarimg` + `cv2` + Kotlin policy validator): **PASS**
- **Validación física en ZimaOS (`192.168.31.69`) + teléfono Android real:** **`NOT_RUN`** (pendiente de ejecución por el operador tras cargar la imagen R1.7.3).
