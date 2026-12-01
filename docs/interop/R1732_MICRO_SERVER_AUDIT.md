# Michi Micro Server — R1.7.3.2 Final Closure Audit

- **Fecha:** 2026-11-30 / 2026-12-01 UTC
- **Repositorio:** `pitydah/michi-micro-server`
- **Rama:** `fix/r173-pairing-recovery` (Draft PR #27 → `refactor/killcritic-interop-r1`)
- **HEAD de partida del cierre final:** `6c65f7ca92061f7615176e0b687d33bc0f4efdd9` (código funcional previo `64d831a1425ae7dfeb70c2094a0172502c9984f9`, CI Run `46543780800`: **23/23 PASS**, 3 publish skipped)
- **Commit funcional definitivo R1.7.3.2:** `cb10dc36c67da7e3058f7a5b623facec877bb714`
- **Referencias externas (estrictamente solo lectura, sin modificar):**
  - `pitydah/michi-music-mobile`: HEAD `c01631d9ec088e4a21534214fa0a93b4b3255d40`, código funcional `b5c9af5f2dd4f2914c15d400b38df9e1322f0c9b` (PR #33, commits `62a4e6d0` + `b5c9af5f`, CI código Run `46544195795` 9/9 PASS, CI docs Run `46548541776` 9/9 PASS; APK definitivo `versionCode 841`, SHA-256 `09bdb91f4f23b09ea7b29d0d5035790702d7a25838e3d58ffb26d63624ed52d3`).
  - `pitydah/michi-link`: `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`).

---

## 1. Disciplina de Verificación y Metodología

| Disciplina | Estado en entorno Antigravity | Aplicación real en R1.7.3.2 |
|---|---|---|
| `code-review` | Instalada (`coderabbit/skills/code-review/SKILL.md`) | Auditoría de bordes de seguridad WS/CSWSH, TOCTOU, códigos de error y diffs sin regresiones visuales. |
| Systematic debugging | Aplicada | Reproducción determinista de bugs de debounce/starvation/post-logout, fallo de esquema en CSWSH y fallback silencioso Bearer→Cookie. |
| TDD & Concurrency testing | Aplicada | Suite Node (`14/14`) + suite Rust con barreras `tokio::sync::Barrier` (`9/9`) + validación real en contenedor Docker vivo. |
| Verification before completion | Aplicada | `fmt`, `clippy -D warnings`, `cargo test --workspace` (`688/688`), contratos WebUI/Stream, Playwright/pytest (`7/7`), build OCI canónico AMD64, certificación cruzada Mobile real y rollback seguro. |
| Estética WebUI / Quiet Hi-Fi | **EXCLUIDA POR MANDATO (§3)** | Cero modificaciones en CSS, HTML, branding, logos, favicon o `r1731_webui_visual_only.patch`. |

---

## 2. Separación de Cambios Históricos R1.7.3.1 (`6b2dc75e`)

Preservada intacta sin reescribir historia remota: `docs/interop/patches/r1731_webui_visual_only.patch` aísla los 3 hunks visuales de `styles.css` del commit `6b2dc75e`. Ni `64d831a142` ni `cb10dc36c6` tocan ningún archivo CSS/HTML/estético.

---

## 3. Hallazgos Confirmados y Cerrados en R1.7.3.2 (Convergencia + Cierre Final)

| ID | Sev. | Fase | Hallazgo confirmado | Commit de cierre |
|---|---|---|---|---|
| **R1732-C01** | **P0** | C | TOCTOU entre lectura SQLite, verificación Ed25519 y `record_home_session` frente a revocación o re-enrolación concurrente. | `64d831a142` |
| **R1732-C02** | **P1** | C | Cast inseguro `body.membership.serial as i64` con riesgo de wraparound en seriales `> i64::MAX` y falta de rechazo a seriales negativos corruptos. | `64d831a142` |
| **R1732-C03** | **P1** | C | Lock envenenado en `AirCatProducerSecurityState` no fallaba cerrado en `check_home_member_authorization`, y una cancelación del futuro HTTP entre `COMMIT` SQLite y `advance_member_serial_and_expire` podía omitir la expiración en RAM. | **`cb10dc36c6`** (`is_lock_poisoned`, `unwrap_or(true)`, `MemberSessionInvalidationGuard` RAII) |
| **R1732-D01** | **P2** | D | Política de rollback `--mode full-with-config` carecía de advertencia explícita de seguridad sobre posible reversión de revocaciones Home/roles/seriales al restaurar SQLite pre-upgrade. | **`cb10dc36c6`** (aviso en script + `--mode container-only` recomendado por defecto) |
| **R1732-E01** | **P1** | E | `StaleGeneration` transitorio en `home_auth_session_handler` respondía siempre `403 MEMBERSHIP_STALE`, lo cual en Mobile `62a4e6d0` (`HomeSessionAuthority.kt`) elimina el certificado local aunque el serial siga vigente. | **`cb10dc36c6`** (`503 SESSION_STORE_UNAVAILABLE` si `serial >= member_min_serial`; `403 MEMBERSHIP_STALE` solo si `serial < member_min_serial`; `403 MEMBER_REVOKED` si revocado) |
| **R1732-F01** | **P1** | F | CSWSH en `/api/v1/events` y `/api/ws` sin validación `Origin` contra `Host`, más ausencia de cap/timeout/aborto en primera trama WS y falta de CA privada en `start_sync_peers`. | `64d831a142` |
| **R1732-F02** | **P1** | F | Un header `Authorization: Bearer invalido` no verificado eximía la validación CSWSH de `Origin` y `extract_token_from_headers` caía silenciosamente a `Cookie: michi_web_session`; además faltaba coherencia de esquema `http`/`https`, rechazo de múltiples headers `Origin`/`Host` o `Host` malformado, y cobertura del timeout WS sobre `is_event_token_still_valid()`. | **`cb10dc36c6`** (`validate_ws_cookie_origin_strict`, `extract_bearer_token_from_headers`, cero fallback a cookie, timeout unificado) |
| **R1732-G01** | **P1** | G | Debounce único sobrescribía `pairing` ↔ `home_enrollment`, funciones muertas en `app.js` y respuestas fuera de orden. | `64d831a142` |
| **R1732-G02** | **P2** | G | Posible inanición del debounce bajo ráfagas continuas y potencial render tardío de PINs/solicitudes Home tras logout o cambio de usuario si una petición en vuelo resolvía después de `teardownProtected()`. | **`cb10dc36c6`** (`maxWaitMs = 1000`, `_authEpoch`, `_liveRefreshCoordinator.reset()`, revalidación `canPerformProtectedAction()` tras cada `await`) |
| **R1732-H01** | **P2** | H/I | Validación live en contenedor Docker de AirCat FLAC original + Range 206 + Michi Control/Queue + SSE live con cierre por revocación + rollback seguro `--mode container-only`. | **`cb10dc36c6`** (verificado en contenedor vivo) |
