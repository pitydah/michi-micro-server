# Micro Server Physical Pairing Recovery Report (Line B — MS-PH01..MS-PH09)

- **Estado Línea B:** `MS_PH_LOCAL_PASS_PENDING_CONTRACT_OR_PHYSICAL`
- **Contrato verificado:** `v1+r1.7.2+ml006-locked` (`vendor/michi-link @ c21692c8a47e6d141df8d3a26fed619a1cc531ff`)
- **Referencias Mobile contrastadas (solo lectura):**
  - `pitydah/michi-music-mobile` @ `fix/r1732-physical-pairing-recovery` (`6f4206284ea71b80e2a2f69b755a32b2d8bdcd17`)
  - `R1732_PHYSICAL_PAIRING_SERVER_BACKLOG.md` (`SB-01`, `SB-02`, `SB-03`)
  - `R1732_PHYSICAL_PAIRING_RECOVERY_REPORT.md`
  - `R1732_PHYSICAL_PAIRING_TEST_MATRIX.md`

## Diagnóstico diferencial de causas raíz (sin atribución errónea)

| Obligación | Clasificación | Resultado local | Detalle técnico verificado |
|---|---|---|---|
| **MS-PH01** | `NOT_REPRODUCED` (sin defecto backend) | `LOCAL_PASS` | `pair.rs` valida desafío Ed25519, anti-replay (`MAX_SEEN_CHALLENGE_NONCES=4096`), límite activo (`MAX_PAIRING_DISPLAY_ENTRIES=64`), no expone PIN en `PairStartResponse`, exige HTTPS+admin+`no-store` en `GET /api/v1/pair/sessions`, cancelación atómica irreversible y `pin: null` en estados terminales (`SB-03`). |
| **MS-PH02** | `CONTRACT_GAP` (`SB-01`) | `BLOCKED_CONTRACT` (propuesta local PASS) | `GET /api/v1/server/info` carece de flag explícito `features.pair_start_v1`. Confirmado que `vendor/michi-link/schemas/server-info.schema.json` admite `features.*: boolean` y `ServerInfoDto.kt` / `ServerPinCapabilityPolicy.kt` están preparados. ADR + fixture + test entregados sin mutación unilateral. |
| **MS-PH03** | `COVERAGE_GAP` + `MOBILE_DEPENDENCY` | `LOCAL_PASS` (servidor) / `BLOCKED_CONTRACT` (Mobile early return) | El servidor aísla estrictamente scopes: un token emitido por PIN convencional jamás otorga membresía Home ni acceso AirCat y no existe downgrade automático. El retorno anticipado Home en Mobile 938 corresponde a OpenCode. |
| **MS-PH04** | UX WebUI (`SB-02`, dueño A07) | `LOCAL_PASS` (cruzado A07) | WebUI aclara en 9 idiomas que el PIN se inicia desde Mobile, degrada `#btn-pin-sessions-refresh` a `btn-ghost` y diferencia vacío/espera/error/PIN disponible. |
| **MS-PH05** | Auditoría eventos + UX A07 | `LOCAL_PASS` | `pair.rs` emite `pairing_sessions_updated` en `started`, `resolved`, `failed`, `confirmed`, `cancelled` sin secretos; `08-link.js` reconcilia por `session_id`/`request_id`, conserva foco y limpia PIN al expirar localmente. |
| **MS-PH06** | `COVERAGE_GAP` (físico bloqueado por CameraX en 933) | `LOCAL_PASS` / `BLOCKED_EXTERNAL` físico | `aircat.rs` emite QR `michi.aircat.home.enrollment.v1` + SVG decodificable, aprobación explícita, roster, membresía y revocación probados en `test_r173_pairing_browser_e2e.py` y `home_trust_v2_tests.rs`. El crash físico era `QrCameraScanner.kt:76` en Mobile. |
| **MS-PH07** | `CONFIG_RISK` (CA privada LAN) | `LOCAL_PASS` / `BLOCKED_EXTERNAL` físico | TLS real con CA fixture probado sin `-k` ni bypass; WebUI distingue `tls_configured`, `tls_listener_ready` y `android_trust_verification_status` sin falsos verdes. |
| **MS-PH08** | Procedencia de candidato | `LOCAL_PASS` / `BLOCKED_EXTERNAL` físico | Manifiesto correlaciona HEAD, árbol, gitlinks, bundles servidos, revisión OCI y checklist no destructivo para ZimaOS. |
| **MS-PH09** | Certificación E2E completa | `LOCAL_PASS` (laboratorio) / `BLOCKED_EXTERNAL` (H20 físico) | Suites Rust + browser HTTPS + `test_ms_physical_pairing_k201.py` (`GPH-01`..`GPH-09`) verifican laboratorio local. H20 físico permanece `BLOCKED_EXTERNAL` hasta prueba con APK 938 + ZimaOS. |

## Resumen de denominadores Línea B
- **Local auditado:** `9/9`
- **Local satisfecho:** `8/9` (`MS-PH01`, `MS-PH03` servidor, `MS-PH04`, `MS-PH05`, `MS-PH06` lab, `MS-PH07` lab, `MS-PH08` local, `MS-PH09` lab)
- **Bloqueado por contrato interrepositorio:** `1/9` (`MS-PH02` — pendiente aprobación OpenCode/Link para activar `features.pair_start_v1`)
- **Bloqueado externamente por hardware/ZimaOS:** `4/9` en su componente físico (`MS-PH06`, `MS-PH07`, `MS-PH08`, `MS-PH09` — H20 sin promover)
