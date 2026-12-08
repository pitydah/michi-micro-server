# Informe Final de Convergencia Correctiva Adversarial K22-R3 — Michi Micro Server

## 1. Encabezado de Procedencia y Veredicto

- **Veredicto**: `PARTIAL_WITH_EXTERNAL_BLOCKERS` (`READY_FOR_PRODUCTION = false`)
- **Rama de integracion**: `k22-r3/main-integration-gate` -> PR protegido a `main`
- **Commit base (K22-R2)**: `b55573fdd3d596bc917a9433cdda5f85d291c6af` (tree `31fca5c125dd082d7685a4ec32ca2a13e59e277e`)
- **Commit de codigo certificado**: `97432be4ecbe7d7655fef34daa16aee719a14035` (tree `a207893579ae2942ea1aebb6ccf407d6f1962018`)
- **Michi Music Mobile (solo lectura, limpio)**: `master` en `8f526bc211e692d5bb6cba2f65f9fc2950d53f11` (rama `fix/r1732-physical-pairing-recovery` en `953c178c645f86eceb1dd44b7de27656d84556c3`, codigo funcional `2e6cce12421b946de5afef0695c7d81ae39845d9`)
- **Michi Link (solo lectura, pin congelado)**: `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)
- **Michi Music Stream (solo lectura, pin congelado)**: `c7b80f588369cb02179ebbc987944ff40eb9248b`

## 2. Puntuaciones Independientes (Sin Sumar Denominadores)

Formula aplicada en todos los tracks: `verified_points = sum(weight for t in tickets if t.status in ("VERIFIED", "NOT_A_DEFECT"))`, auditada por `scripts/verify_k22_r3_certification.py` (en `python3`, `python3 -O`, `--self-test` y `--check-head-bindings`).

| Registro | Verificado | Parcial / Bloqueado Externo | Denominador | Fuente Auditable |
|---|---:|---:|---:|---|
| R2 Track W (WebUI, 11 tickets) | `100` | `0` | `100` | `docs/k22-r3/R3_R2_OBLIGATIONS.json` |
| R2 Track I (Interop, 10 tickets) | `94` | `6` (`I08` `BLOCKED_CLIENT`) | `100` | `docs/k22-r3/R3_R2_OBLIGATIONS.json` |
| R2 Track MSH (Backend, 10 tickets) | `100` | `0` (servidor; `V20-V22` cliente / `V45` hardware) | `100` | `docs/k22-r3/R3_R2_OBLIGATIONS.json` |
| R2 Track C (Certificacion, 6 tickets) | `78` | `22` (`C03` `BLOCKED_EXTERNAL`) | `100` | `docs/k22-r3/R3_R2_OBLIGATIONS.json` |
| **R3 Correctivo (25 tickets)** | **`97`** | **`3` (`R3-E02` `PARTIAL_ENV_BLOCKED`)** | **`100`** | `docs/k22-r3/R3_CORRECTIVE_LEDGER.json` |

### Trazabilidad Inmutable Restaurada (`docs/k22-r3/R3_SOURCE_CROSSWALK.json`)

- **32 criterios originales Gemini (`CSS-01..11`, `HTML-01..12`, `UX-01..05`, `ARCH-01..04`)**: `32/32 VERIFIED`.
- **14 hallazgos MSV-F (`MSV-F01..14`)**: `14/14 VERIFIED`.
- **16 subtareas MSV (`MSV-01..16`)**: `16/16 VERIFIED`.
- **45 criterios V (`V01..V45`)**: `45/45 server_side_status = PASS`; `41/45 overall_status = PASS`, `3/45 BLOCKED_CLIENT` (`V20`, `V21`, `V22`), `1/45 BLOCKED_HARDWARE` (`V45`).
- **144 criterios adversariales R3 (`R3-T001..R3-T144`)**: `143 PASS`, `1 PARTIAL_ENV_BLOCKED` (`R3-T127`: Chromium y Firefox PASS, WebKit Linux `ENV_MISSING_SHARED_LIBS`), `0 FAIL`. Nota: los 144 criterios se trazan a suites verificadas en `R3_TEST_INVENTORY.json` y no equivalen a 144 archivos de test aislados.

## 3. Desarrollo Realizado y Defectos Corregidos

1. **Integridad, Idempotencia Linealizable y AirCat Push Durable (`R3-A01..A05`, Migracion 059)**
   - `operation_idempotency_journal` en SQLite + single-flight `tokio::sync::Notify` + reconciliacion de arranque `IN_FLIGHT -> UNKNOWN` (`409 OPERATION_OUTCOME_UNKNOWN`).
   - Playlists CAS en transaccion unica `BEGIN IMMEDIATE` con desplazamiento de posiciones en dos fases, `DELETE /api/v1/playlists/:id/entries/:entry_id`, `POST /api/v1/playlists/:id/play` y `PUT /api/v1/settings/safe` CAS con los 9 locales canonicos (`de,en,es,fr,it,ja,pt,ru,zh`).
   - AirCat Push: admision atomica con cuotas y margen libre de disco, dedupe seguro para privacidad, subida reanudable por chunks (`PUT /api/v1/aircat/push/:sid/chunks/:offset`), validacion real de contenedor con `infer` + `lofty` (`415 INVALID_AUDIO_CONTENT` fail-fast en chunk 0), publicacion sin sobrescritura (`hard_link` + `fsync`), journal durable `aircat_push_journal` (`INTENT -> PUBLISHED_FILE -> INDEXED`), manejo honesto de `/music:ro` (`202 IMPORT_PENDING`, `MUSIC_ROOT_READ_ONLY`) y reintento explicito `POST /api/v1/aircat/push/:sid/retry` contra raiz escribible autorizada (`MICHI_AIRCAT_IMPORT_ROOT` -> `import_0`).

2. **Seguridad, Autorizacion Granular y Contratos (`R3-B01..B05`, `R3-NEW-01..05`)**
   - Defaults conservadores solo-lectura para dispositivos PIN y Home recien vinculados; separacion estricta de `stream.read` frente a `catalog.read`; `RoutePolicy::RequireAllScopes`; `ResourceAllowlist` fail-closed; `GlobalHubPolicies`; solicitudes aisladas por principal y aprobacion atomica por subconjunto; CAS en edicion y revocacion de grants.
   - Nuevos defectos P0 descubiertos y resueltos durante R3:
     - `R3-NEW-01`: Filtrado por principal, scopes y allowlist en WebSocket `/api/v1/events` con terminacion inmediata al revocar.
     - `R3-NEW-02`: Endurecimiento de rutas legacy `/api/*` para bloquear mutaciones destructivas de sesiones no-admin (`403`).
     - `R3-NEW-03`: `POST /api/v1/rooms/:id/play` exige `[PlaybackControl, OutputControl]`, `playback/output` exige `OutputControl`, `policy/lan` exige `AdminOnly`.
     - `R3-NEW-04`: Conflicto explicito `If-Match` vs `expected_revision` y 9 locales en `PUT /api/v1/settings/safe`.
     - `R3-NEW-05` (detectado en vivo por `R1732HomeMembershipLabTest` de Mobile): `GET /api/v1/playback/state` emitia `"queue_id": null` en un servidor sin cola activa, rompiendo `PlaybackStateDto.queueId: String = ""` en Kotlinx; corregido a string vacio `""` manteniendo lectura pura sin escrituras DB.
   - Paridad estricta MS-PH10.4 booleana en `05-live-status.js` (25/25 matriz PASS), correlador actualizado a las 22 fases de `PairingDiagnostics.kt` (40/40 pytest PASS), fuente unica `R3_CONTRACT_BUNDLE/canonical_scopes_presets.json` con test anti-deriva y propuesta Michi Link exportada y validada con `contract-policy.py` (196 archivos, 0 violaciones) sin modificar `vendor/michi-link`.

3. **Catalogo a Escala 100k (`R3-C01..C04`)**
   - Cursores opacos enlazados `cur1_*` (`409 STALE_CURSOR`, `400 INVALID_CURSOR`), headers `X-Michi-Pagination-Truncated` / `X-Michi-Total-Tracks` / `X-Michi-Catalog-Revision`, tabla indexada `catalog_albums` con IDs `alb_v2_<24hex>` y `409 AMBIGUOUS_ALBUM_ALIAS`, `Vary: Authorization` en artwork 200/304, limite 16 MiB en Sync (`413`).
   - Benchmark real SQLite **100,000 tracks / 5,000 albumes** (`target/release-evidence/k22-r3/catalog_scale_100k.json`): `tracks` paginado p95 = `38 ms`, `albums` paginado p95 = `5 ms`, detalle de album = `3 ms`, `EXPLAIN QUERY PLAN`: `SEARCH tracks USING COVERING INDEX idx_tracks_album_id_order (album_id=?)`.

4. **WebUI Residual Real y Medible (`R3-D01..D06`)**
   - Maquina pura `qhSelectHeroState()` de 10 estados y eliminacion de 14 nodos muertos `.hero-atmosphere`/`.hero-equalizer`/`.hero-rings`.
   - Mini-player slim adaptativo en vistas admin inactivas: **+28 px** reales recuperados (`768 px -> 796 px`), objetivo tactil >= 44 px, overflow 0 px en 320 px.
   - Panel `#msh-access-grants-panel` conectado a los 5 presets canonicos, CAS `expected_revision`, solicitudes pendientes y 6 politicas globales.
   - Contraste WCAG 2.2 AA efectivo (alfa compuesto): minimo `6.31:1` (oscuro) y `5.19:1` (claro).
   - `ETag` SHA-256 + `304 Not Modified` + `Vary: Accept-Encoding` en `static_files.rs`; 17 modulos JS ordenados (`08b-link-msh-access.js`, `12b-settings-peers.js`, 0 escrituras foraneas); 265/265 tests Node, 216 escenas shell, 20/20 a11y, 8/8 modales, 12/12 visual diff en Chromium y Firefox (`min_protected_ratio = 0.3968`, `max_outside_roi = 0.2104%`).

## 4. Verificacion de Artefactos, Migracion/Rollback y Laboratorio HTTPS Real

| Artefacto | Ruta | SHA-256 | Resultado |
|---|---|---|---|
| Imagen Docker AMD64 Staging | `target/release-evidence/k22-r3/michi-micro-server-k22-r3-amd64.tar` | `df151e26877df68238807bf4c24449f80fe5db0d70d663c5b282d74871c2fc5d` | `PASS` (Rust 1.88, `load` + `inspect` + smoke estricto TLS) |
| Patch acumulativo `b55573fd..97432be4` | `target/release-evidence/k22-r3/patches/k22_r3_cumulative.patch` | `f4cea2883a38e892a75b128278c23a8f95f0c403350af6cf8607408ef73e48e5` | `PASS` (`git apply --check` + `write-tree == a207893579ae2942ea1aebb6ccf407d6f1962018`) |
| Propuesta Michi Link (sin publicar) | `target/release-evidence/k22-r3/michi_link_r3_proposal.patch` | `3d22e93a4ad3a0b9c34b39a7a2cd1483eea8b76224563ac57537379e54a89499` | `PASS` (`contract-policy.py` 196 archivos; `SB01 = SIGNOFF_PENDING`) |
| Laboratorio Migracion/Rollback | `target/release-evidence/k22-r3/migration_rollback_lab.log` | `616be1cd6beef5fa728486b4e9dc789d7b290b2a997e15363f6bc77fe5f4594a` | `PASS` (`v29->v59`, `v58->v59`, rollback exacto a `v58`, audio intacto) |
| Smoke TLS Estricto + Mobile Live HTTPS | `target/release-evidence/k22-r3/docker_smoke_strict_tls.log` | `7b9d8c15e4dbca47db25dc5ea97915ccbf834b5d2e5a5046e55742746c136f87` | `PASS` (`curl --cacert`, `/music:ro` 202 + retry `import_0` 200, Mobile `R1732PinLabTest` 1/1 + `R1732HomeMembershipLabTest` 2/2) |
| Manifiesto de Hashes | `target/release-evidence/k22-r3/SHA256SUMS` | Verificado en disco | `PASS` |

## 5. Bloqueadores Externos y Proximas Acciones por Dueno

1. **Operador / ZimaOS (`H20_PHYSICAL = NO-GO`, `MS_PH10 = ROOT_CAUSE_PENDING`)**: Ejecutar la matriz fisica de `docs/k22-r3/K22_R3_OPERATOR_RUNBOOK.md` con respaldo verificado, volumen `/cache:rw`, `/music:ro` y captura real `MichiInterop` + boundary events.
2. **OpenCode / Michi Music Mobile (`MOBILE_MSH = BLOCKED_CLIENT`)**: Adoptar los contratos de `docs/k22-r3/K22_R3_MOBILE_HANDOFF.md` (`/api/v1/access/me`, paginacion por cursor en reemplazo de `fetchLibrary()`, `alb_v2_*`, playlists CAS, AirCat Push reanudable y desacoplo multi-servidor en `RemoteViewModel.kt` para V20-V22).
3. **Mantenedores Michi Link (`SB01 = SIGNOFF_PENDING`)**: Revisar y aprobar `docs/k22-r3/K22_R3_LINK_SIGNOFF.md` y `target/release-evidence/k22-r3/michi_link_r3_proposal.patch` antes de actualizar el pin `vendor/michi-link`.
4. **Entorno WebKit / Apple (`WEBKIT_LINUX = ENV_MISSING_SHARED_LIBS`, `NATIVE_SAFARI = NOT_RUN_EXTERNAL_PLATFORM`)**: Instalar librerias compartidas de sistema (`libicu74`/`libflite1`) en runner Linux para WebKit Linux y validar Safari nativo en hardware macOS/iOS.
