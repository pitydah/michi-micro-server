# Michi Micro Server

[![CI](https://github.com/pitydah/michi-micro-server/actions/workflows/ci.yml/badge.svg)](https://github.com/pitydah/michi-micro-server/actions/workflows/ci.yml)
[![Última release](https://img.shields.io/github/v/release/pitydah/michi-micro-server?include_prereleases&label=release)](https://github.com/pitydah/michi-micro-server/releases)
[![Licencia: GPL-3.0-only](https://img.shields.io/badge/license-GPL--3.0--only-blue)](LICENSE)
[![Rust 1.88](https://img.shields.io/badge/rust-1.88-000?logo=rust)](rust-toolchain.toml)

> **Tu música. Tu red. Tu control.**
>
> Un servidor musical liviano y autoalojado, y un hub de audio distribuido para
> el ecosistema Michi, escrito en Rust.

![Panel de Michi Micro Server](docs/screenshots/dashboard-dark.png)

Michi Micro Server reúne tu biblioteca musical, tus dispositivos de escucha, las
sesiones de reproducción y la administración del servidor en una única
plataforma local, pensada primero para audio. Está diseñado para una red
doméstica o un despliegue privado pequeño: la biblioteca queda en tu
almacenamiento, el servidor queda en tu hardware y la reproducción puede pasar
del navegador al propio servidor y a endpoints de audio Michi compatibles.

No es un servidor multimedia genérico ni un servicio en la nube. Micro Server es
el servidor compacto del ecosistema Michi: local-first, apto para ejecutarse sin
interfaz y construido para coordinar música sin quitarle el control al oyente.

## Por qué Michi Micro Server

- **Local-first y autoalojado.** La biblioteca, la base de datos, la identidad y
  la configuración viven en tu hardware.
- **Solo audio, por diseño.** Sin pipeline de video, sin transcodificador
  multimedia genérico y sin servicios de fondo ajenos al producto.
- **Liviano para una máquina pequeña.** Un workspace Rust con un único binario
  de servidor, persistencia SQLite y una WebUI estática.
- **Modular, no monolítico.** Biblioteca, metadatos, streaming, reproducción,
  sincronización, receptores, descubrimiento y seguridad son crates separados.
- **Reproducción distribuida con límites honestos.** La reproducción en
  navegador, la reproducción autónoma del servidor y la reproducción en
  receptores son modos distintos, con garantías distintas.
- **Procesamiento de audio transparente.** Signal Truth expone lo que se sabe
  de la fuente, el transporte y la salida en lugar de insinuar una cadena
  bit-perfect.
- **Interoperabilidad segura.** Identidad criptográfica, emparejamiento, acceso
  con alcance y revocación forman parte del producto, no son agregados.
- **Nativo del ecosistema Michi.** Michi Link es el contrato; AirCat transfiere
  archivos originales; Michi Sync coordina estado y subidas; los receptores y
  las salas enrutan audio.

## Superficie del producto

| Área | Qué incluye |
| --- | --- |
| **Biblioteca** | Escaneo multi-raíz, metadatos, carátulas, búsqueda, playlists, favoritos, ratings, bookmarks, historial, M3U, inspección de duplicados y salud de biblioteca. |
| **Reproducción** | Reproducción en navegador, reproducción autónoma del servidor, colas, shuffle/repeat, sesiones, handoff y colas guardadas. |
| **Audio** | Streaming HTTP Range, direct play, transcodificación con FFmpeg, HLS VOD de una sola rendition y negociación explícita de capacidades. |
| **Signal Truth** | Fuente, formato, procesamiento, salida y verificación por separado; DAC físico y bit-perfect quedan como `Unverified`. |
| **Michi Link** | Identidad del servidor, descubrimiento mDNS/Whisker, pairing por PIN y QR, autorización de dispositivos, membresía Home, permisos y revocación. |
| **AirCat** | Transferencia autorizada de archivos originales, validación de manifiestos y grants, integridad SHA-256, chunks reanudables y publicación controlada. |
| **Michi Sync** | Sincronización de estado, manifiestos, subidas por bloques, coordinación entre pares, Lamport/epoch y recuperación. |
| **Michi Hub** | Catálogo remoto, administración delegada, grants, settings seguros, actividad y eventos en tiempo real. La adopción en el cliente sigue pendiente. |
| **Audio distribuido** | Descubrimiento y negociación de receptores, sesiones, playback chains y enrutamiento por grupos de salas. El multiroom sincronizado en hardware sigue pendiente de validación física. |
| **Broadcast** | Radio por Internet, fuentes externas, podcasts/RSS e ingesta con protección SSRF. |
| **Seguridad** | Identidad Ed25519, contraseñas Argon2, TLS, SPKI pinning, Home Root Authority, scopes ACL, rate limiting, idempotencia y auditoría. |
| **Administración** | Módulos, almacenamiento, diagnóstico, servicios, jobs, backups, restore, centro de transferencias, versión y detección de updates. |
| **Integraciones** | Home Assistant/MQTT, subset OpenSubsonic, soporte Snapcast en la capa de salas, scrobbling ListenBrainz/Last.fm, API HTTP, CLI y TUI. |

## Mapa de documentación

- [Arquitectura](docs/ARCHITECTURE.md) — crates, límites, autoridades de estado y flujo de datos.
- [Referencia de API](docs/API.md) — `/api/v1`, rutas legacy, autenticación, paginación y errores.
- [Michi Link](docs/MICHI_LINK.md) — el contrato de interoperabilidad y su estado actual.
- [Runbook de AirCat](docs/AIRCAT_RUNBOOK.md) — operación y diagnóstico de transferencias.
- [Estado del proyecto](docs/PROJECT_STATUS.md) — madurez, evidencia y límites abiertos.
- [Roadmap](docs/ROADMAP.md) — estado canónico de capacidades y próximos pasos.
- [Notas de despliegue](docs/CASAOS_ZIMAOS.md) — empaquetado CasaOS/ZimaOS.
- [Capturas](docs/screenshots/README.md) — procedencia de las imágenes de la WebUI.

## El ecosistema Michi

```mermaid
flowchart TB
    subgraph Control["Plano de control"]
        Mobile["Michi Music Mobile\n(integración de cliente pendiente)"]
        Player["Michi Music Player"]
        Web["WebUI"]
    end

    subgraph Server["Plano de servidor"]
        Micro["Michi Micro Server\nRust · Axum · SQLite"]
        Peer["Par de Michi Sync"]
    end

    subgraph Audio["Plano de audio"]
        Stream["Michi Music Stream\nreceptor"]
        DAC["DAC / parlantes"]
    end

    Mobile -->|"Michi Link"| Micro
    Player -->|"Michi Link"| Micro
    Web -->|"/api/v1"| Micro
    Micro <-->|"Michi Sync"| Peer
    Micro -->|"Perch / PawPass / TailSync"| Stream
    Micro -->|"enrutamiento de salas (beta)"| Stream
    Stream -->|"RTP PCM"| DAC
    Micro -->|"MQTT"| HA["Home Assistant"]
    Micro -->|"AirCat"| Import["Raíz de importación autorizada"]
```

La regla arquitectónica es deliberada:

> **Control ≠ Servidor ≠ Endpoint de audio.**

Un controlador pide algo. El servidor posee el catálogo, la sesión y el estado de
orquestación. El endpoint de audio reproduce la señal. Michi Micro Server es el
plano del servidor; no es un control remoto ni un DAC.

Michi Micro Server también es distinto de **Michi Music Server**, el servidor
compañero de mayor escala del ecosistema (llamado *Michi Big Server* en notas de
planificación antiguas). Micro Server es el miembro liviano y enfocado en audio.

## Motor de biblioteca musical

Micro Server indexa música local y mantiene un catálogo estable en disco:

- Escaneo recursivo de una o más raíces, con watcher de archivos para detectar
  cambios después del escaneo inicial.
- Extracción de metadatos con Lofty: título, artista, álbum, album artist, track
  y disco, año, género, duración, bitrate, sample rate, bit depth, canales y
  carátula embebida.
- Identidad estable de track derivada de la ruta relativa dentro de la
  biblioteca, para que un cambio de punto de montaje no reescriba el catálogo.
  Las vistas de álbum y artista se derivan del mismo catálogo.
- Búsqueda full-text y filtros por campo (`artist:`, `album:`, `year:>`,
  `format:`); también existe un endpoint de búsqueda avanzada.
- Playlists convencionales, smart playlists, import/export M3U y compartición de
  playlists.
- Favoritos, ratings, bookmarks, historial de reproducción y estadísticas.
- Salud de biblioteca: archivos faltantes, ilegibles, desglose por formato,
  cantidad de lossless e inspección de duplicados.
- Acceso paginado con cursores keyset para bibliotecas grandes; la paginación
  legacy por offset sigue disponible por compatibilidad.

El scanner omite symlinks, continúa ante archivos ilegibles y registra metadatos
desconocidos en lugar de abortar el escaneo. La API de biblioteca es
deliberadamente de lectura mayoritaria: las operaciones destructivas de
mantenimiento tienen alcance y autenticación propios.

## Motor de reproducción

La reproducción es una capacidad de primera clase del servidor, no un efecto
secundario de la WebUI:

- **Reproducción en navegador** mediante la WebUI y la API de streaming.
- **Reproducción autónoma** para que el servidor mantenga una proyección de
  reproducción y continúe sin un controlador conectado.
- **Control remoto** de play, pause, seek, cola, selección de salida, shuffle y
  repeat a través de la API.
- **Sesiones de reproducción** que persisten la cola y la posición activas, se
  restauran tras un reinicio cuando el estado persistido lo permite y exponen un
  handoff explícito.
- **Handoff y transferencia** entre servidor, navegador y pares compatibles con
  el vocabulario Michi Link/PawPass. Perch representa la autoridad remota del
  stream; TailSync transporta el estado de reproducción.
- **Selección de salida** entre navegador, salida local del servidor y
  receptores. Los grupos de salas enrutan la reproducción a varios destinos.

Michi Micro Server no afirma que el fanout a receptores sea multiroom
sincronizado. Las sesiones nativas de receptor se orquestan individualmente; el
multiroom sincronizado en hardware sigue sujeto a la cualificación física de
clock sync.

## Motor de audio y streaming

- Streaming HTTP Range con semántica `200`, `206` y `416`.
- Direct play del archivo original cuando el cliente puede consumirlo.
- Transcodificación on-demand a MP3, Ogg u Opus mediante FFmpeg cuando está
  configurado.
- HLS VOD de una sola rendition para clientes que necesitan audio segmentado.
- Manejo explícito de formatos: MP3, FLAC, Ogg, Opus, AAC, M4A, WAV, AIFF, DSF y
  DFF son reconocidos por el scanner y la capa de metadatos.
- Negociación de capacidades entre servidor, cliente y receptor; el servidor
  anuncia solo lo que el build y la configuración actuales soportan realmente.
- Los destinos de reproducción se eligen explícitamente: navegador, motor local
  o receptor registrado.

Mantené separadas estas capas al leer el producto:

1. **Formato de origen** — lo que contiene el archivo.
2. **Formato transportado** — lo que lleva el stream.
3. **Procesamiento** — direct play, remux o transcodificación.
4. **Salida** — el sink elegido y sus capacidades negociadas.
5. **Verificación** — lo que realmente se observó o midió.

La ausencia de transcodificación no prueba una salida bit-perfect. Michi Micro
Server no afirma reproducción bit-perfect, verificada contra DAC físico ni
certificada Hi-Res. Signal Truth informa `Unverified` donde la cadena no fue
confirmada físicamente.

## Signal Truth

Signal Truth es la superficie de transparencia de la cadena de reproducción.
Separa:

| Capa | Significado |
| --- | --- |
| **Source** | Identidad del track y formato original del archivo. |
| **Format** | Sample rate, bit depth y canales conocidos por metadatos. |
| **Processing** | Si se seleccionó direct play, remux o transcodificación. |
| **Output** | El sink o receptor elegido y la cantidad de sinks activos. |
| **Verification** | Lo observado, lo declarado y lo que sigue sin verificar. |

La distinción entre *observado*, *declarado*, *negociado* y *verificado
físicamente* es intencional. Que un receptor anuncie una capacidad no es lo
mismo que una medición que pruebe que la señal llegó al DAC sin cambios.

## Michi Link

Michi Link es el contrato estable de interoperabilidad entre Michi Micro Server
y los clientes nativos. Micro Server es una implementación de ese contrato; no
lo modifica unilateralmente.

- Identidad persistente del servidor y `server_id`.
- Identidad Ed25519, Michi ID y presencia firmada.
- Resolución de endpoints por mDNS (`_michi-link._tcp.local`) y descubrimiento
  multicast Whisker (`224.0.0.167:53318`).
- Flujos de pairing por PIN y QR, sesiones acotadas, protección anti-replay y
  rate limit por IP.
- Sesiones autenticadas de dispositivo, refresh de tokens, negociación de
  capacidades, listado de dispositivos autorizados y revocación.
- Membresía Home, solicitudes de permisos y grants con alcance para acceso
  delegado.

`POST /api/v1/pair/start` y `/pair/confirm` están implementados. La capacidad
`features.pair_start_v1` se **omite deliberadamente** de `server/info` mientras
el sign-off entre repositorios sigue pendiente. Los clientes deben interpretar
la ausencia del flag como `unknown`, no como `false`.

## AirCat

AirCat es la vía autorizada para transferir **archivos musicales originales**,
no un atajo de streaming genérico.

- **Pull:** un cliente emparejado pide un manifiesto, recibe un grant firmado con
  vencimiento y descarga el original con soporte Range y verificación de
  integridad del inode en cada límite de chunk.
- **Push:** un cliente propone una transferencia, sube chunks reanudables y el
  servidor verifica tamaño y SHA-256 antes de publicar.
- Los manifiestos están acotados; los grants tienen alcance, vencimiento y firma
  de la autoridad Home.
- La publicación es controlada y no sobrescribe: staging, publicación por
  hard-link, `fsync` y un journal durable evitan que un archivo parcialmente
  publicado aparezca como importación terminada.
- Los permisos son granulares (`aircat.pull`, `aircat.push`, restricciones de
  raíz de destino) y la revocación se chequea durante la transferencia.
- Los estados distinguen **recibido**, **verificado**, **preparado** y
  **publicado**.

El estado crítico es `IMPORT_PENDING`. Un `202 Accepted` con `IMPORT_PENDING`
significa que el archivo quedó en staging y validado, pero **no publicado**
porque la raíz de biblioteca es de solo lectura. Los clientes no deben mostrarlo
como éxito. Un operador puede reintentar contra una raíz de importación
autorizada y escribible; solo un `PUBLISHED` confirmado por el backend significa
que el archivo está en la biblioteca.

## Michi Sync

Michi Sync coordina pares y estado; no es AirCat ni handoff de reproducción:

- Intercambio de manifiestos paginado con semántica explícita de
  `has_more`/cursor.
- Subidas reanudables por chunks con identidad de contenido SHA-256 y deduplicado
  seguro para privacidad.
- Sincronización de estado de reproducción con relojes lógicos Lamport,
  identidad de boot y precedencia de epoch para resolver conflictos.
- Coordinación entre pares, reintentos y recuperación de transferencias
  interrumpidas.
- El tráfico remoto de sync falla cerrado según la política de red configurada.

No confundas Sync con AirCat (transferencia de originales), Handoff (autoridad
de reproducción), PawPass (transferencia cooperativa), TailSync (payload de
reproducción) ni exploración remota de bibliotecas. Cada uno tiene una
responsabilidad distinta.

## Michi Hub

La superficie Hub expone capacidades del servidor para clientes remotos:

- Catálogo remoto y navegación de álbumes.
- Acceso a playlists y administración delegada.
- Control de reproducción e inspección de cola.
- Solicitudes de permisos, perfiles de acceso y grants con alcance.
- Settings seguros, actividad y eventos en tiempo real.
- Diagnóstico sanitizado que no expone rutas, secretos ni otros principals.

El backend está implementado y probado. La adopción en Michi Music Mobile sigue
pendiente; la presencia de endpoints Hub no implica que todas las pantallas
móviles estén integradas.

## Audio distribuido y multiroom

- Michi Music Stream es el endpoint de audio; Michi Micro Server es el servidor.
- Los receptores se descubren, emparejan, negocian capacidades y se supervisan
  con un ciclo de sesión y heartbeat.
- Las playback chains y los grupos de salas enrutan reproducción a varios
  destinos.
- La capa de salas incluye soporte Snapcast, pero la API actual informa
  `snapcast_available: false`; el multiroom sincronizado no se anuncia como
  listo para producción.
- El volumen por dispositivo y el enrutamiento de salidas están disponibles en
  las APIs de receptores y salas.
- Home Assistant puede observar y controlar la reproducción por MQTT.

La sincronización multiroom física no está certificada en hardware. La evidencia
de laboratorio y simuladores es útil, pero no equivale a una cualificación de
clock sync medida entre dispositivos.

## Broadcast: radio, podcasts y fuentes externas

- Emisoras de radio por Internet con favoritos, búsqueda y URLs de stream.
- Fuentes externas para URLs directas y HLS.
- Fuentes de podcast/RSS con ingesta de episodios.
- Validación de URLs con protección SSRF: se rechazan rangos privados,
  link-local, ULA e IPv4-mapped; el DNS se fija por hop y los redirects se
  manejan explícitamente.
- Gestión de fuentes y diagnóstico de conexión en la WebUI.

No hay integración con servicios comerciales de streaming musical. Este servidor
no incluye conectores de Spotify, Apple Music, Tidal ni similares.

## Identidad, seguridad y control de acceso

- Identidad Ed25519 y presencia firmada; la clave raíz Home persistente se crea
  una vez y nunca se regenera en silencio.
- Hashing de contraseñas con Argon2 para cuentas locales.
- TLS con SPKI pinning para el transporte Home/AirCat; las rutas Home y AirCat
  estrictas fallan cerradas cuando TLS no está configurado.
- Sesiones de dispositivo por token, refresh tokens y revocación.
- Scopes ACL tipados y presets (`catalog.read`, `playlist.write`,
  `output.control`, `rooms.manage`, `library.maintenance`,
  `settings.write.safe` y otros), más allowlists por recurso.
- Solicitudes de permisos y flujos de aprobación para acceso delegado.
- Rate limiting, claves de idempotencia para mutaciones, cuerpos acotados y
  autorización por ruta.
- Audit log para acciones relevantes de seguridad.
- Protección SSRF para tráfico saliente de fuentes e ingesta.

Tres roles son distintos: un **administrador** gestiona el servidor; un
**dispositivo autorizado** tiene un grant con alcance; un **miembro Home** tiene
una relación de membresía con la autoridad Home. No son sinónimos.

Michi Fortress, Michi Slap y Michi Account no son productos implementados en este
servidor y no deben presentarse como integraciones disponibles.

## Administración del servidor

- Estado de módulos y configuración.
- Almacenamiento, salud de mounts y mantenimiento de biblioteca.
- Diagnóstico, estado de servicios y logs estructurados.
- Actividad, jobs y vistas de auditoría.
- Backup y restore del estado de configuración/base de datos.
- Gestión de dispositivos, permisos y transferencias.
- Información de versión y detección de updates.
- Instalación y actualización por Docker para Linux, ZimaOS, CasaOS y NAS
  compatibles.

El updater detecta releases publicadas usando SemVer y reporta versiones
disponibles. **No reemplaza automáticamente una imagen Docker en ejecución.** La
actualización sigue siendo una acción explícita del operador.

## WebUI

La WebUI es la superficie nativa del servidor, no un producto separado. Está
construida alrededor del sistema visual **Quiet Hi-Fi** y la identidad **Feline
Hi-Fi Atelier** de Michi, con el acento azul hielo de Micro Server, iconos Fluent
autoalojados, números tabulares para datos musicales y un layout responsive.

| Dashboard (oscuro) | Dashboard (claro) |
| --- | --- |
| ![Dashboard oscuro](docs/screenshots/dashboard-dark.png) | ![Dashboard claro](docs/screenshots/dashboard-light.png) |

| Biblioteca | Playlists |
| --- | --- |
| ![Biblioteca](docs/screenshots/library-dark.png) | ![Playlists](docs/screenshots/playlists-dark.png) |

| Settings |
| --- |
| ![Settings](docs/screenshots/settings-dark.png) |

Las superficies reales incluyen Dashboard, Library (Songs/Albums), Playlists
(Browse, Smart, Backup), Broadcast, Scan, Michi Link (pairing, dispositivos
autorizados, permisos, Transfer Center), Status, Settings (apariencia,
música/almacenamiento, reproducción, dispositivos/salas, integraciones,
updates/backups, avanzado), History y Chains. Now Playing, Signal Truth y la cola
viven en el riel derecho persistente y en el mini-player.

La UI soporta nueve idiomas (`en`, `es`, `pt`, `de`, `fr`, `it`, `ru`, `zh`,
`ja`), navegación por teclado, foco visible, reduced motion y breakpoints
responsive. La procedencia de las capturas está documentada en
[docs/screenshots/README.md](docs/screenshots/README.md).

## Integraciones

| Integración | Alcance |
| --- | --- |
| **Home Assistant / MQTT** | Descubrimiento de sensores y botones, estado de now playing, comandos de reproducción y volumen. El transporte MQTT es plaintext; usalo en una red confiable. |
| **OpenSubsonic** | Subset deliberado JSON-only (22 endpoints), opt-in y con autenticación. Sin paridad XML ni paridad de podcasts/radio/bookmarks/gestión de usuarios de Subsonic; algunos endpoints son stubs. |
| **Snapcast** | Modelo de rooms/clients/groups en el crate de salas. La API actual informa `snapcast_available: false`; el multiroom sincronizado sigue pendiente. |
| **ListenBrainz / Last.fm** | Scrobbling mediante el registro de historial cuando está configurado. |
| **Clientes HTTP** | `/api/v1` es la superficie de integración; `/api/*` legacy se mantiene para clientes existentes. |
| **CLI / TUI** | SDK `michi-client`, cliente de terminal `michi-tui` y binario del servidor. |

## Arquitectura

```mermaid
flowchart TB
    subgraph Interface["Capa de interfaz"]
        API["michi-api\nAxum HTTP / WebSocket / SSE / WebUI"]
        TUI["michi-tui"]
        OS["michi-opensubsonic"]
        HA["michi-homeassistant"]
    end

    subgraph Contract["Contrato y dominio"]
        Link["michi-link\nprotocolo, roles, eventos, tokens"]
        Identity["michi-identity\nEd25519 / Michi ID vendorizado"]
        Core["michi-core\nmodelos y targets de dominio"]
    end

    subgraph Orchestration["Orquestación"]
        Playback["michi-playback"]
        Receivers["michi-receivers"]
        Rooms["michi-rooms"]
        Sync["michi-sync"]
    end

    subgraph Infrastructure["Infraestructura"]
        DB["michi-db\nSQLite / migraciones"]
        Scanner["michi-scanner"]
        Streaming["michi-streaming"]
        Security["michi-security"]
        Connect["michi-connect\ndescubrimiento / Scent"]
        Ingest["michi-ingest"]
    end

    Interface --> Contract
    Interface --> Orchestration
    Orchestration --> Contract
    Orchestration --> Infrastructure
    Contract --> Core
```

El workspace contiene 21 crates de biblioteca más el binario `michi-server`. El
crate canónico de identidad se vendoriza desde Michi Link y se excluye
deliberadamente del workspace. Ver [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)
para el inventario completo de crates, autoridades de estado, persistencia y
recuperación.

## Inicio rápido

### Docker Compose (código actual)

```bash
git clone https://github.com/pitydah/michi-micro-server.git
cd michi-micro-server
mkdir -p music config cache
docker compose build
docker compose up -d
```

Abrí `http://localhost:9090`. El compose por defecto usa host networking para
que el descubrimiento mDNS y Whisker llegue a la LAN. Montá tu música como solo
lectura y mantené `config/` y `cache/` persistentes.

### Imagen publicada

La última release pública de GitHub al momento de esta actualización es
`v1.0.0-rc.2`. Los tags GHCR `1.0.0-rc.1` y `1.0.0-rc.2` fueron verificados como
disponibles; `rc.3`, `rc.4` y `latest` no. Verificá un tag antes de fijarlo:

```bash
docker manifest inspect ghcr.io/pitydah/michi-micro-server:1.0.0-rc.2
docker run -d --name michi --network host \
  -v "$PWD/music:/music:ro" \
  -v "$PWD/config:/config" \
  -v "$PWD/cache:/cache" \
  ghcr.io/pitydah/michi-micro-server:1.0.0-rc.2
```

### Desde el código fuente

```bash
rustup toolchain install 1.88.0
cargo build --release -p michi-server
MICHI_MUSIC_PATH=/path/to/music \
MICHI_CONFIG_PATH=./config \
MICHI_CACHE_PATH=./cache \
./target/release/michi-server
```

Configurá `MICHI_AUTH_USERNAME` y `MICHI_AUTH_PASSWORD` antes de exponer el
servidor fuera de una red confiable, y revisá la configuración TLS/Home si usás
pairing, AirCat o acceso delegado.

## Configuración

| Variable | Default | Propósito |
| --- | --- | --- |
| `MICHI_PORT` | `9090` | Puerto HTTP |
| `MICHI_TLS_PORT` | `9443` | Puerto HTTPS cuando TLS está configurado |
| `MICHI_PUBLIC_HTTPS_URL` | — | URL HTTPS pública para clientes y descubrimiento |
| `MICHI_ADVERTISE_HOST` | — | Host/IP anunciado en la LAN |
| `MICHI_MUSIC_PATH` | `/music` | Raíz(es) de biblioteca, separadas por coma |
| `MICHI_CONFIG_PATH` | `/config` | Configuración persistente, base de datos e identidad |
| `MICHI_CACHE_PATH` | `/cache` | Caché de carátulas, HLS y staging |
| `MICHI_DATABASE` | `sqlite:///config/michi.db` | URL de la base SQLite |
| `MICHI_SYNC_NAME` | `michiserver` | Nombre de par/display |
| `MICHI_AUTH_USERNAME` | — | Habilita autenticación local cuando se define |
| `MICHI_AUTH_PASSWORD` | — | Contraseña de administrador |
| `MICHI_ALLOW_REGISTRATION` | `false` | Permite autorregistro |
| `MICHI_MQTT_HOST` | — | Broker MQTT de Home Assistant |
| `MICHI_AIRCAT_IMPORT_ROOT` | — | Raíz escribible de destino para publicación AirCat |
| `MICHI_DEPLOYMENT_PLATFORM` | `docker` | Contexto de despliegue (`docker`, `zimaos`, `casaos`) |
| `PUID` / `PGID` | `1000` | Ownership de archivos en runtime |

La referencia completa de configuración y API está en [docs/API.md](docs/API.md).

## Notas de despliegue

- **Red:** se recomienda host networking. El bridge NAT rompe el descubrimiento
  mDNS y Whisker; si necesitás bridge, documentá el trade-off y proporcioná
  endpoints explícitos.
- **Puertos:** `9090/tcp` HTTP, `9443/tcp` HTTPS, `53318/udp` Whisker,
  `5353/udp` mDNS.
- **Volúmenes:** montá `/config`, `/cache` y `/music`; mantené `/music` como solo
  lectura salvo que uses una raíz de importación escribible explícita para
  AirCat.
- **Permisos:** configurá `PUID`/`PGID` con el dueño de la biblioteca y de los
  volúmenes persistentes.
- **Health:** `GET /health/ready` es la sonda de salud del contenedor.
- **Backup:** respaldá `/config` (base de datos, identidad del servidor, clave
  raíz Home, material TLS y settings). Respaldá `/cache` solo si necesitás
  staging o artefactos generados.
- **Upgrade:** respaldá `/config`, descargá o compilá la nueva imagen, conservá
  los volúmenes y fijá el tag anterior para rollback.
- **Rollback:** restaurar la imagen anterior con el mismo `/config` preserva
  identidad, base de datos, dispositivos vinculados y certificados.
- **ZimaOS/CasaOS/NAS:** ver [docs/CASAOS_ZIMAOS.md](docs/CASAOS_ZIMAOS.md) y el
  runbook de instalación del ecosistema para empaquetado y upgrades.

## Estado de capacidades

La matriz siguiente se genera desde `spec/v1/product-truth.json` con
`scripts/generate_product_truth.py`. No la edites a mano. Se mantiene en inglés
porque es el formato generado.

<!-- BEGIN GENERATED V1 FEATURE MATRIX -->
| Feature | Release Scope | Maturity | Description |
| :--- | :---: | :---: | :--- |
| **adaptive_hls** | `post-v1` | ⚪ `unavailable` | Multi-bitrate adaptive ABR / DASH streaming |
| **autonomous_playback** | `v1-beta` | 🟡 `beta` | Server-side autonomous playback projection |
| **backup** | `core` | 🟢 `stable` | Database backup, export and restoration |
| **gapless** | `post-v1` | ⚪ `unavailable` | Sample-perfect gapless audio playback |
| **handoff** | `v1-beta` | 🟡 `beta` | Direct stream handoff between peers |
| **hls_vod** | `core` | 🟢 `stable` | Single-rendition HLS VOD audio streaming |
| **library** | `core` | 🟢 `stable` | Library scanning, indexing and browsing with watcher |
| **opensubsonic** | `subset` | 🟡 `beta` | OpenSubsonic compatible subset layer (JSON-only) |
| **pawpass_v1** | `v1-beta` | 🟡 `beta` | PawPass distributed playback transfer target and source |
| **perch_client_v1** | `v1-beta` | 🟡 `beta` | Perch authority client, gate and takeover |
| **playback_history** | `core` | 🟢 `stable` | Play history tracking, stats and scrobbling |
| **playlists** | `core` | 🟢 `stable` | CRUD playlists, smart playlists and M3U import/export |
| **receivers** | `v1-beta` | 🟡 `beta` | Michi Link v1-lite receiver playback plane |
| **rooms** | `v1-beta` | 🟡 `beta` | Multi-room group playback routing |
| **search** | `core` | 🟢 `stable` | Full-text library search with field filters |
| **security** | `core` | 🟢 `stable` | Argon2 auth, bearer tokens, rate limiting and security headers |
| **stream** | `core` | 🟢 `stable` | HTTP Range streaming (200/206/416) and direct play |
| **sync** | `core` | 🟢 `stable` | State sync with Lamport logical clocks and epoch precedence |
| **tailsync_v1** | `v1-beta` | 🟡 `beta` | TailSync playback state synchronization |
| **transcode** | `core` | 🟢 `stable` | On-demand transcoding to MP3/Ogg/Opus via FFmpeg |
<!-- END GENERATED V1 FEATURE MATRIX -->

### Límites honestos

- **Disponibilidad de release:** el árbol de fuentes declara `1.0.0-rc.4`; la
  última release pública de GitHub y los tags GHCR verificados son
  `v1.0.0-rc.2`.
- **Capacidad de pairing:** los endpoints de pairing existen, pero
  `features.pair_start_v1` se omite intencionalmente hasta el sign-off entre
  repositorios.
- **Bit-perfect y Hi-Res:** no se afirman. La base del receptor es PCM S16LE,
  48 kHz, 16-bit estéreo, y Signal Truth informa DAC físico/bit-perfect como
  `Unverified`.
- **Multiroom:** el multiroom sincronizado en hardware sigue pendiente de
  cualificación física; la API de salas informa actualmente
  `snapcast_available: false`.
- **Michi Hub:** backend implementado, adopción del cliente móvil pendiente.
- **Adopción de clientes:** Michi Music Player y Michi Music Mobile consumen el
  backend en etapas distintas; los endpoints disponibles no implican que todas
  las pantallas de cliente estén integradas.
- **OpenSubsonic:** subset JSON-only, opt-in y con autenticación; sin paridad
  completa del protocolo.
- **Validación física:** la cualificación de receptores de hardware y multiroom
  sincronizado sigue incompleta; el estado actual de certificación es
  external-only, no production-ready.
- **Updater:** detecta releases; no reemplaza imágenes Docker automáticamente.
- **Streaming comercial:** sin integraciones Spotify/Apple Music/Tidal.

## Estado del proyecto

Michi Micro Server está en la línea `1.0.0-rc`. El `main` actual incluye el
trabajo de convergencia K22-R3 y K22-R4 (PRs #35, #36 y #37): durabilidad y
ownership de AirCat, paridad Sync/Handoff, ACL granular, paginación keyset,
Signature UX de la WebUI, Transfer Center y cobertura E2E real.

Esto **no es una declaración de GA**. La última release pública de GitHub es
`v1.0.0-rc.2`; el árbol de fuentes es `1.0.0-rc.4`. La cualificación de
receptores de hardware y multiroom sincronizado sigue abierta, y el estado
actual de certificación R4 es external-only. Ver
[docs/PROJECT_STATUS.md](docs/PROJECT_STATUS.md) para el estado respaldado por
evidencia y [docs/ROADMAP.md](docs/ROADMAP.md) para el estado canónico de
capacidades.

## Licencia

GPL-3.0-only. Ver [LICENSE](LICENSE).
