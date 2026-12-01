# Michi Micro Server — R1.7.3.2 Cross-Repo Certification Report

- **Fecha de ejecución:** 2026-12-01 UTC (2026-11-30 21:09–21:12 -03)
- **Entorno de ejecución:** Contenedor Docker aislado (`--network host`) en Linux x86_64 (`PC`), HTTP `19190`/`19192`, HTTPS `19543`/`19545`, CA privada de laboratorio (EC P-256, SAN `IP:127.0.0.1,DNS:localhost`, pin SPKI real). **ZimaOS físico (`192.168.31.69`) y Android físico (`26dfb91d`) NO tocados (`NOT_RUN`).**

---

## 1. Matriz de Procedencia Exacta (Fase I)

| Componente | Identificador / SHA Completo | Notas de procedencia |
|---|---|---|
| **Micro Server (código + binario OCI)** | `64d831a1425ae7dfeb70c2094a0172502c9984f9` | Rama `fix/r173-pairing-recovery`; verificado en vivo vía `GET /api/v1/server/info` (`commit == 64d831a1425ae7dfeb70c2094a0172502c9984f9`). |
| **Imagen Docker OCI (`linux/amd64`)** | `michi-micro-server:r1.7.3.2-64d831a142` | `canonical: true`, `image_id` / `oci_manifest_or_index_digest`: `sha256:56134e4f06e3488ed8c0a7a128ac5339a528cf4c053a28f9f567f3541fd69349`; `oci_config_digest`: `sha256:4bdf76ae11c8ca3bff0b6a73cd11adef410c0ff9d72beeb78210b63a8858d6df`; `published_repo_digest`: `null`. |
| **Tarball OCI SHA-256** | `318df52493131ce35bd1374ce84a57e354c1f9dcab42c999d68d4a4a6cc211cf` | `target/release-evidence/michi-micro-server-r1.7.3.2-64d831a142-amd64.tar` (`224,882,176` bytes). |
| **Mobile (HEAD commiteado + delta local R1.7.3.2)** | HEAD `97a327d619f12d9f4a2574934e6844525e1b19d6` (código base `26e46e2f39f3fa235b9bd766b8382361ba5ab140`) + delta local R1.7.3.2 (incluyendo `R1732PinLabTest.kt`, solo lectura sin modificar) | PR #33 `fix/lote07-pairing-recovery`; repositorio Mobile estrictamente en solo lectura. |
| **APK Mobile R1.7.3.2 (`app-normal-debug-labca.apk`)** | `9eabd39937c496fe818a14205a2deaf0ded32d95e8cde42f9378989072bc35cd` (`versionCode 839`) | Referenciado desde `michi-music-mobile/docs/interop/R1732_MOBILE_APK_DELIVERY.md`; **no instalado en teléfono físico** (`BLOCKED_HARDWARE`). APK R1.7.3.1 previo: `2121bc88fddbcd1d882f31c42b169b4ba5df3c5dfa252adb68f17e17b57d2193` (`versionCode 838`). |
| **Michi Link Canónico** | `c21692c8a47e6d141df8d3a26fed619a1cc531ff` | Contrato `v1+r1.7.2+ml006-locked` (intacto). |

---

## 2. Resultados Reales de Certificación Cruzada (Cliente Kotlin de Producción ↔ Contenedor Docker R1.7.3.2)

Ninguna prueba fue simulada ni ejecutada contra mocks; todas se corrieron vía Gradle sobre el código Kotlin real de `pitydah/michi-music-mobile` contra el contenedor Docker `michi-micro-server:r1.7.3.2-64d831a142` con TLS real + SPKI pin real + verificación estricta de `info.commit == 64d831a1425ae7dfeb70c2094a0172502c9984f9`.

| Test Real de Mobile | Comando Exacto | JUnit XML (`tests / skipped / failures`) | Tiempo | Flujo Verificado |
|---|---|---|---|---|
| `org.michimusic.link.M71LabMicroTest` | `./gradlew :michi-link-client:testDebugUnitTest --tests "org.michimusic.link.M71LabMicroTest" --rerun-tasks` | **1 / 0 / 0 (PASS)** | `0.657s` | `GET /api/v1/server/info` (SHA exacto `64d831a142...`, `tls_ready=true`), QR legacy `{michi:"v1",url,code}`, `POST /api/v1/pair/qr/:code/claim` con `QrClaimRequest { client_device_id }`, `device_id` autoritativo del servidor, `GET /api/v1/playback/state`. |
| `org.michimusic.mobile.devices.home.M71HomeLabTest` | `./gradlew :app:testNormalDebugUnitTest --tests "org.michimusic.mobile.devices.home.M71HomeLabTest" --rerun-tasks` | **1 / 0 / 0 (PASS)** | `1.966s` | `HomeEnrollmentCoordinator` real + Ed25519 + OkHttp SPKI pin: `enrollment/challenge` → `enrollment/request` → admin `approve` → `enrollment/status` → `auth/challenge` → `auth/session` → `getPlaybackState()` → admin `home/revoke` → fallo inmediato post-revocación. |
| `org.michimusic.mobile.sync.R1732PinLabTest` | `./gradlew :app:testNormalDebugUnitTest --tests "org.michimusic.mobile.sync.R1732PinLabTest" --rerun-tasks` | **1 / 0 / 0 (PASS)** | `0.683s` | `GET /api/v1/server/info` (SHA exacto `64d831a142...`), `POST /api/v1/pair/start` (`ED25519_CHALLENGE`), lectura admin HTTPS del PIN real en `/api/v1/pair/sessions`, `POST /api/v1/pair/confirm`, rechazo de replay single-use. |
| Smoke WSS + CSWSH + SSE en contenedor vivo | `zimaos_upgrade_r1731_docker_run.sh` + handshake TLS/WSS Python | **PASS** | — | Upgrade `r1.7.3.1-6b2dc75e02` → `r1.7.3.2-64d831a142` (persistencia de `michi_id`, `michi_home_id`, `tls_spki_sha256`), SSE `200 text/event-stream`, WSS same-origin `101`, CSWSH cross-origin `403 CSWSH_ORIGIN_MISMATCH`, rollback limpio `full-with-config`. |

---

## 3. Limitaciones Honestamente Declaradas

1. **Certificación física ZimaOS (`192.168.31.69`) + Android (`26dfb91d`):** **`NOT_RUN` (0%)** — teléfono no conectado (`BLOCKED_HARDWARE`) y despliegue físico prohibido sin autorización del operador.
2. **Transferencia AirCat real desde Mobile APK + descubrimiento multicast físico en LAN Wi-Fi:** **`NOT_RUN`** en el cliente Android físico (verificados en profundidad del lado servidor por `aircat_tests` `11/11`, `interop_r1_7_3_2_convergence_tests` y `interop_r1_6_discovery_cert_tests` `5/5`).
3. **Working tree Mobile R1.7.3.2:** El delta R1.7.3.2 local de Mobile (`R1732PinLabTest.kt`) estaba presente en el árbol de trabajo de OpenCode sobre `97a327d6`; si OpenCode publica un commit posterior de Mobile, repetir los 3 comandos Gradle anteriores toma ~2 minutos contra `michi-micro-server:r1.7.3.2-64d831a142`.
