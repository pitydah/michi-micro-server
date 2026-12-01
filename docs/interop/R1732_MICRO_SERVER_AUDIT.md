# Michi Micro Server — R1.7.3.2 Final Convergence Audit

- **Fecha:** 2026-11-30
- **Repositorio:** `pitydah/michi-micro-server`
- **Rama:** `fix/r173-pairing-recovery` (Draft PR #27 → `refactor/killcritic-interop-r1`)
- **HEAD inicial auditado:** `6b2dc75e02dc1889c8b9a7e24f9557ddef7f4920` (CI Run `46465240610`: `23/23 PASS`, 3 publish skipped)
- **Baseline previo:** `a1d04ec7a696521452f5c5069e4bc82fd43dc5bb`
- **Referencias externas (solo lectura):**
  - `pitydah/michi-music-mobile`: HEAD `97a327d619f12d9f4a2574934e6844525e1b19d6` (código funcional `26e46e2f39f3fa235b9bd766b8382361ba5ab140`, PR #33, CI `46522797740` 9/9 PASS)
  - `pitydah/michi-link`: `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)

---

## 1. Inventario de Skills Utilizadas y Metodologías Aplicadas (§5)

| Disciplina | Estado en entorno Antigravity | Aplicación real en R1.7.3.2 |
|---|---|---|
| `code-review` | Instalada (`coderabbit/skills/code-review/SKILL.md`) | Revisión sistemática de diffs y bordes de seguridad/concurrencia. |
| Systematic debugging | Metodología aplicada manualmente | Reproducción determinista del bug de debounce en `app.js` + trazado de funciones muertas y ventanas TOCTOU en `aircat.rs`. |
| Test-driven development (TDD) | Metodología aplicada manualmente | Suite determinista Node (`10/10`) para Fase B + suite Rust con barreras `tokio::sync::Barrier` (`7/7`) para Fases C/E/F/H. |
| Verification before completion | Metodología aplicada manualmente | Re-ejecución completa de `fmt`, `clippy -D warnings`, `cargo test --workspace` (`686/686`), contratos, Chromium E2E, build OCI canónico y certificación cruzada contra Mobile real. |
| Rust / Concurrency / Security / Networking / Docker / Architecture | Metodologías aplicadas manualmente | Endurecimiento CAS/generación por miembro sin locks en I/O, protección CSWSH + cap/timeout WS, CA privada saliente en `rustls`, build OCI canónico `linux/amd64`. |
| Auditoría estética WebUI / Quiet Hi-Fi | **EXCLUIDA POR MANDATO (§3)** | Cero cambios estéticos CSS/HTML/logo/branding/favicon/Quiet Hi-Fi. |

---

## 2. Separación de Cambios Mezclados en Commit R1.7.3.1 `6b2dc75e` (§4)

Se auditó cada archivo y hunk de `6b2dc75e02dc1889c8b9a7e24f9557ddef7f4920` (19 archivos, `+1149 / -33`). **No se revierte ni reescribe la historia remota**; los cambios visuales quedan preservados intactos, excluidos de las métricas de interoperabilidad y exportados como patch no destructivo en `docs/interop/patches/r1731_webui_visual_only.patch`.

### 2.1 Cambios de Interoperabilidad Puros (16 archivos)
- `Cargo.lock` — dependencia `tokio-tungstenite` TLS `rustls-tls-webpki-roots`.
- `apps/michi-server/src/main.rs` — ALPN `http/1.1` + `serve_connection_with_upgrades`.
- `crates/michi-api/Cargo.toml` — feature `rustls-tls-webpki-roots`.
- `crates/michi-api/src/lib.rs` — preservación `wss://` / `https://` → `wss://` en peers sync.
- `crates/michi-api/src/routes/v1/aircat.rs` — anti-rollback SQLite `home_members` + eventos `home_enrollments_updated` + expiración sesiones RAM.
- `crates/michi-api/src/routes/v1/events.rs` — pre-auth `Cookie`/`Bearer` en handshake WS upgrade.
- `crates/michi-api/src/routes/v1/pair.rs` — eventos `pairing_sessions_updated` (0 PIN) + `Retry-After: 60` en `429`.
- `crates/michi-db/src/lib.rs` — `get_home_member_by_id`.
- `crates/michi-api/tests/interop_r1_7_3_1_security_tests.rs` — pruebas Fase B/C/E.
- `docs/interop/R1731_MICRO_SERVER_*.md` (7 archivos) — evidencia documental R1.7.3.1.

### 2.2 Cambios Funcionales WebUI Indispensables para Interoperabilidad (1 archivo + 1 hunk)
- `crates/michi-api/static/app.js` (hunks `@@ -1330,6 +1330,23 @@`, `@@ -1337,6 +1354,12 @@`, `@@ -1349,17 +1372,28 @@`) — suscripción live `wss://` para auto-refresco de sesiones PIN y Home.
- `tests/e2e/test_r173_pairing_browser_e2e.py` (hunk 1: `@@ -592,8 +592,12 @@`) — verificación de renderizado live de PIN por `wss://` sin refresco manual.

### 2.3 Cambios Visuales WebUI (Preservados de Forma Independiente — Excluidos de Interop)
- `crates/michi-api/static/styles.css` (3 hunks: `@@ -187,7 +187,7 @@`, `@@ -288,7 +288,7 @@`, `@@ -582,13 +582,33 @@`) — `aspect-ratio` en logo/hero y visibilidad del logo en sidebar colapsado. Exportado de forma trazable a `docs/interop/patches/r1731_webui_visual_only.patch`.
- `tests/e2e/test_r173_pairing_browser_e2e.py` (hunk 2: `@@ -627,5 +631,63 @@`) — verificación multi-viewport de identidad visual. Mantenida como protección no bloqueante del repo, fuera del alcance R1.7.3.2.

---

## 3. Hallazgos Confirmados en R1.7.3.2 (P0 – P3)

| ID | Sev. | Área | Hallazgo confirmado en `6b2dc75e` | Resolución R1.7.3.2 |
|---|---|---|---|---|
| **R1732-C01** | **P0 (elevado)** | Fase C (Home TOCTOU) | En `home_auth_session_handler` existía ventana TOCTOU entre la lectura SQLite (`get_home_member_by_id`), la verificación Ed25519 y `record_home_session`: una revocación o re-enrolación/cambio de roles concurrente podía dejar publicada una sesión nueva para un miembro ya revocado o con serial obsoleto (además `record_home_session` no verificaba `revoked_members`). | **CORREGIDO:** Generación monotónica por miembro (`member_auth_generation`) + piso de serial (`member_min_serial`) + revalidación DB pre-publicación + publicación atómica `try_record_home_session_checked` + verificación en `lookup_home_session` + `advance_member_serial_and_expire`. Verificado con barreras deterministas `tokio::sync::Barrier`. |
| **R1732-C02** | **P1** | Fase C (Conversión numérica) | `(body.membership.serial as i64) < member_rec.serial` realizaba cast estrecho `u64 as i64`, produciendo wraparound negativo para seriales `> i64::MAX` y no detectando seriales negativos corruptos en SQLite. | **CORREGIDO:** Conversión segura `u64::try_from(member_rec.serial)` con fallo cerrado `503 MEMBERSHIP_STORE_CORRUPT` si `< 0`. |
| **R1732-B01** | **P1** | Fase B (Debounce eventos) | `scheduleLivePairingRefresh(kind)` compartía un único temporizador sobrescribiendo `kind`: `pairing` → `home_enrollment` dentro de 150 ms perdía el refresco de PIN; además invocaba funciones inexistentes (`loadPairedDevices`, `loadHomeEnrollmentPending`, `loadHomeMembers`), convirtiendo `home_enrollments_updated` en un no-op silencioso, y carecía de fencing ante respuestas fuera de orden. | **CORREGIDO:** `createLiveRefreshCoordinator` acumula categorías pendientes, coalesca repetidos, evita duplicados concurrentes (`inFlight`/`dirty`), invoca las funciones reales (`loadPairingSessions`, `loadEcosystemDevices`, `refreshHomeEnrollmentRequests`, `refreshHomeRoster`, `loadHomeTrustInfo`) y agrega secuencias monotónicas (`_pairingSessionsReqSeq`, `_homeEnrollmentsReqSeq`) para descartar respuestas obsoletas. |
| **R1732-E01** | **P1** | Fase E (CSWSH WebSocket) | `events_handler` y `/api/ws` aceptaban `Cookie: michi_web_session` sin validar `Origin` contra `Host`, permitiendo Cross-Site WebSocket Hijacking desde orígenes terceros. | **CORREGIDO:** `validate_ws_cookie_origin` rechaza orígenes cruzados o `null` con `403 CSWSH_ORIGIN_MISMATCH` en upgrades con cookie, preservando `same-origin` y `Authorization: Bearer`. |
| **R1732-E02** | **P1** | Fase E (WS Timeout / Cap / Leaks) | `handle_events_socket` esperaba indefinidamente el primer frame `{"token":"..."}` sin timeout ni tope de conexiones no autenticadas, y no abortaba la tarea hermana en `tokio::select!`. | **CORREGIDO:** Semáforo acotado (`MAX_UNAUTH_WS_HANDSHAKES = 32`, `429 WS_UNAUTH_LIMIT`), timeout `10s` (`AUTH_TIMEOUT`) y `.abort()` explícito de la tarea perdedora en `events.rs` y `ws.rs`. |
| **R1732-E03** | **P1** | Fase E (Peer TLS CA privada) | `start_sync_peers` usaba `tokio_tungstenite::connect_async` solo con raíces WebPKI públicas, sin soporte para CA privada de laboratorio/Home en peers `wss://`. | **CORREGIDO:** `build_outbound_ws_tls_connector` carga raíces WebPKI + CA privada PEM opcional (`MICHI_SYNC_CA_CERT_PATH` / `MICHI_TLS_CA_CERT_PATH`) con validación X.509 estricta (cero bypass). |
| **R1732-F01** | **P2** | Fase F (QR Legacy `client_device_id`) | Mobile envía `QrClaimRequest { client_device_id }` mientras Micro espera `QrClaimBody { device_name?, device_type? }`. | **AUDITADO Y CERRADO:** `device_id` debe seguir siendo 100% autoritativo del servidor (`Uuid::new_v4()`); ignorar `client_device_id` preserva compatibilidad con Mobile sin delegar identidad al cliente. Documentada propuesta futura ML-007 sin modificar Michi Link. |
| **R1732-I01** | **P0 (cierre)** | Fase I (Certificación cruzada) | R1.7.3.1 había cruzado Mobile contra `a1d04ec7` previo al cierre `6b2dc75e`. | **RESUELTO EN R1.7.3.2:** Certificación cruzada ejecutada contra el contenedor Docker canónico R1.7.3.2 exacto usando los tests reales de Mobile (`M71LabMicroTest` y `M71HomeLabTest`). |
