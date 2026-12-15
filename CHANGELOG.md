# Changelog

## [Unreleased]

### Documentation

- Rebuilt `README.md` as a product-facing overview of Michi Micro Server, with
  an equivalent Spanish `README.es.md`.
- Added a central documentation index, real WebUI screenshots with provenance,
  and refreshed architecture, API, Michi Link, project-status and roadmap
  documents.
- Reconciled release truth: the source tree is `1.0.0-rc.4`, while the latest
  public GitHub release and verified GHCR tags are `1.0.0-rc.2`.
- Documented AirCat `IMPORT_PENDING` semantics, `pair_start_v1` gating, Signal
  Truth limits, multiroom/physical-validation boundaries and client-adoption
  status without changing code or contracts.
- Removed stale migration counts, embedded-WebUI descriptions and historical
  phase checklists from current product documentation.

## [1.0.0-rc.4] - 2026-09-27

### Added
- **Multi-Interface Multicast Discovery**: Enlace automático de socket multicast Whisker en todas las interfaces de red IPv4 locales activas para entornos multi-NIC (ZimaOS, Docker, bridges de red), resolviendo caídas de anuncios UDP entre subredes.
- **Provisional mDNS Receiver Convergence**: Registro provisional y seguro en Scent para receptores de streaming descubiertos por mDNS que superan verificación estricta Ed25519 de identidad vía `GET /api/v1/server/info`, permitiendo emparejamiento físico inmediato y elevación transparente a presencia firmada completa (`WhiskerSigned`).

### Changed
- Actualización de versiones canónicas del workspace, paquetes de tienda ZimaOS y manifiestos de despliegue a `1.0.0-rc.4`.
- Detección automática de adaptador de red local en script de certificación de hardware físico (`scripts/esp32_hardware_gate.sh`).

### Fixed
- Resuelta la condición de carrera y ventana de ceguera donde receptores físicos de streaming no eran reconocidos por el servidor si el multicast inicial no se recibía por la ruta por defecto.

## [1.0.0-rc.3] - 2026-09-21

### Added
- **ZimaOS / CasaOS Store Delivery & Normalization**: Soporte y empaquetado determinista para ZimaOS App Store y CasaOS con metadatos normalizados y generación canónica en `dist/`.
- **Dynamic Frontend Cache Busting & Build Identity**: Versionado determinista de assets basado en la versión del paquete y hashes de contenido, junto con identidad inmutable del build Git expuesta mediante `/api/v1/server/info`.
- **Physical Hardware Qualification Pipeline**: Ingestión y verificación estricta de evidencia de hardware físico para Raspberry Pi (`scripts/qualify_rpi_runtime.py`) y ZimaOS appliance (`scripts/verify_zimaos_install.py`).

### Changed
- Actualización de versiones canónicas del workspace, manifiestos Docker y metadatos de despliegue a `1.0.0-rc.3`.
- Consolidación del ledger de release gates para requerir evidencia física falsifiable previa a GA.

### Fixed
- Corregida discrepancia entre el Git SHA ejecutado y el SHA certificado en la evidencia física de ZimaOS.
- Resueltos defectos de entrega y visualización de iconos en el catálogo de aplicaciones de ZimaOS/CasaOS.

## [1.0.0-rc.2] - 2026-09-17

### Added
- **Truthful UI State & Persistence**: Controls de configuración (incluyendo `cover_art_enabled` y `sidebar_collapsed`) ahora reflejan con exactitud el estado del backend, permaneciendo deshabilitados mientras el estado es indeterminado.
- **Canonical Deployment Platform Guidance**: Detección canónica de plataforma de despliegue (`docker`, `zimaos`, `casaos`) con instrucciones específicas de actualización contextuales en API y Web UI.
- **Settings Rail & Complete i18n Parity**: Paridad completa de internacionalización en todos los idiomas soportados (`en`, `es`, `zh`, `ja`, `de`, `fr`) para la barra de configuración y modal de actualización.
- **Robust Multi-Arch Release Pipeline**: Flujos de CI/CD para release multiplataforma con validación de digest GHCR y certificación de compresión binaria.

### Changed
- Actualización de versiones canónicas del workspace y manifiestos de despliegue a `1.0.0-rc.2`.
- Integración de contratos web UI y auditoría de paridad i18n en el proceso de verificación.

### Fixed
- Corregida discrepancia en la detección de plataforma de despliegue canónica en `docker-compose.yml`.
- Eliminadas regresiones de interfaz donde valores booleanos no cargados podían causar estados visuales inconsistentes.

## [1.0.0-rc.1] - 2026-09-05


### Added
- **Release Evidence Ledger**: Marco riguroso de evaluación de evidencia en `release/gates.json`, con clasificación estricta de taxonomías (`STATIC_ANALYSIS`, `INTEGRATION_REAL`, `CONTRACT_SIMULATOR`, `PHYSICAL_HARDWARE`) sin estados hardcodeados.
- **Lamport Logical Clocks & Causal Ordering**: Reconciliación de estados con relojes lógicos Lamport, preservación de procedencia de línea de tiempo y precedencia estricta de encarnación (`epoch`) ante reinicios.
- **Product Truth Spec**: Especificación unificada de capacidades y madurez en `spec/v1/product-truth.json` y subset normativo OpenSubsonic en `spec/v1/opensubsonic.json`.
- **Ecosistema E2E**: Baterías de integración tridireccional Mobile -> Micro -> Stream y cualificación en hardware/emulación QEMU ARM64.
- **Packaging ZimaOS / CasaOS**: Distribución automatizada con assets normalizados y versionado SemVer coordinado con el workspace.

### Changed
- **Canonización de Puertos**: Puerto interno y healthcheck estándar unificado a `9090` en Dockerfile, docker-compose y appliance.
- **Transmisión de Estado WebSocket**: El despachador WebSocket utiliza orden total determinista causal (`has_precedence_over`) en lugar de comparaciones de reloj de pared.
- **OpenSubsonic Range Support**: `/rest/stream` procesa solicitudes parciales con cabeceras `Range` retornando `206 Partial Content` y `416 Range Not Satisfiable`.
- **HLS VOD**: Ruta de codificación universal compatible a AAC estéreo (48kHz) desacoplada de la copia directa de codecs incompatibles en streaming.

### Fixed
- Eliminada dependencia de estados hardcodeados en el release gate.
- Reparada la verificación de procedencia en `/api/v1/sync/state` requiriendo `device_id` explícito.
- Evitada fuga de zombies y descriptores de archivo en pruebas de estabilidad soak prolongadas.

### Known Beta
- Control de receptores y salas multi-room clasificados como `beta` hasta la certificación con hardware físico Michi Stream.
- Protocolo OpenSubsonic implementado como subset v1 deliberado sin afirmar paridad completa del protocolo heredado.

### Deferred
- Reproducción gapless sample-perfect postergada a post-v1 tras certificación en banco de audio.
- Streaming adaptativo ABR / DASH fuera de alcance de la versión Micro.


## [0.2.0] - 2026-07-17

### Added
- Workspace consolidado: 21 crates, linting limpio (clippy -D warnings)
- Web UI premium: paleta oscura, hero strips, sidebar con grid, cache busting, responsive
- Dashboard: cards con métricas reales, estado de reproducción, health, ecosystem
- Library: tabla con tracks, covers, format badges, búsqueda
- Playlists: CRUD, smart playlists con 8 reglas, export M3U
- History: paginada con stats, export JSON, clear
- Chains: cadena de reproducción multi-receptor con drag & drop, volumen por receptor
- Playback: WebSocket sync, handoff (takeover), control remoto REST
- Sync peers: reconexión exponencial con backoff y jitter
- Receivers: mDNS discovery, pairing, session management, offline detection
- Upload resumable: init/chunk/complete con verificación SHA-256
- Webhook: configuración URL, test, trigger post-sync
- Snapshot: estadísticas de biblioteca exportables
- Integrity check: verificación de archivos en disco
- Identidad criptográfica (michi-identity): Ed25519 + ChaCha20-Poly1305
- Descubrimiento (michi-connect): mDNS, QR pairing, verificación de firmas
- Asistente novato (michi-onboard): wizard de configuración inicial
- Ingesta de streams (michi-ingest): RSS/radio, protección SSRF
- Bookmars: guardar y restaurar posición de reproducción
- Job Queue: procesamiento asíncrono con prioridades y reintentos
- Job Queue: persistente con historial, reintentos, prioridades y auditoría
- Radio stations: emisoras con favoritos, búsqueda y stream URLs
- Dynamic Room Groups: modos Party/Relax/Custom multi-room
- Broadcast & Cast: proxy streaming + UI premium
- Mount Guard: monitorización de salud de directorios de música
- Auditoría: registro de cambios con journal de eventos
- Seguridad: rate limiting, security headers, auth middleware en rutas sensibles
- i18n: 9 idiomas (EN, ES, PT, DE, FR, IT, RU, ZH, JA)
- Configuración persistente: UI settings guardados en config.json
- CI: jobs separados (rust, docker, release GHCR)
- Docker: multi-stage build, healthcheck, Docker Compose
- 38 migraciones de base de datos
- 13 nuevos tests para michi-connect

### Changed
- Versión unificada a 0.2.0 en todos los crates
- Licencia consistente GPL-3.0-only
- `michi-webui` removido (código muerto, sin src/)
- CSS reescrito: -1183 líneas, diseño premium
- Cache busting: styles.css?v=2, app.js?v=2
- Polling: 60s con check de visibilidad de página

### Fixed
- Dashboard `missing_files` query invertida corregida
- `PlaybackChainUpdate` ahora soporta `track_id`
- Search avanzado conectado al frontend
- Clippy warnings: todos resueltos (150+)
- Docker build: Rust 1.86 para compatibilidad de crates
