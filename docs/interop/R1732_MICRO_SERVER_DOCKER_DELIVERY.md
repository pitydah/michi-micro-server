# Michi Micro Server — R1.7.3.2 Docker Delivery & Provenance Manifest

- **Serie:** `r1.7.3.2`
- **Arquitectura:** `linux/amd64`
- **Script canónico utilizado:** `bash scripts/build_r17_release_image.sh --series r1.7.3.2 --export-tar --expected-sha cb10dc36c67da7e3058f7a5b623facec877bb714`
- **Estado de procedencia:** `canonical: true`, `dirty_reasons: []`, `binary_reproducibility: source_provenance_canonical_only`
- **Publicación GHCR:** **`published_to_ghcr: false`**, **`published_repo_digest: null`** (NO publicada en GHCR)

---

## 1. Hashes y Digests Reales (Sin Conflación)

Fuente canónica: `target/release-evidence/r1732-image-manifest.json`

| Campo | Valor Exacto |
|---|---|
| `image_tag` | `michi-micro-server:r1.7.3.2-cb10dc36c6` |
| `git_revision` | `cb10dc36c67da7e3058f7a5b623facec877bb714` |
| `michi_link_contract_pin` | `c21692c8a47e6d141df8d3a26fed619a1cc531ff` |
| `contract_version` | `v1+r1.7.2+ml006-locked` |
| `package_version` | `1.0.0-rc.4` |
| `architecture` | `amd64` |
| `base_builder_image` | `rust:1.96.0-bookworm` |
| `base_runtime_image` | `debian:bookworm-slim` |
| `built_at_utc` | `2026-12-01T16:58:07Z` |
| `image_id` | `sha256:d6704f689479c19f60219596ea721ae576ce21f591b4e8a8c4057a02ac6971c7` |
| `oci_manifest_or_index_digest` | `sha256:d6704f689479c19f60219596ea721ae576ce21f591b4e8a8c4057a02ac6971c7` |
| `oci_config_digest` | `sha256:96db400b72011f6eff2f0b863253b54d9188c96ad5dab3f9417c4db3c5a87e99` |
| `published_repo_digest` | `null` (`published_to_ghcr: false`) |
| `size_bytes` (imagen descomprimida) | `838627087` |
| `oci_tarball` | `target/release-evidence/michi-micro-server-r1.7.3.2-cb10dc36c6-amd64.tar` |
| `oci_tarball_size_bytes` | `224867328` |
| `oci_tarball_sha256` | `811b648862378f891162151f63f314d8f9f889c28437ff40ff6c4daccf8a1f90` |
| `oci_tarball_sha256_file` | `target/release-evidence/michi-micro-server-r1.7.3.2-cb10dc36c6-amd64.tar.sha256` |

*(Artefacto intermedio superado: `michi-micro-server:r1.7.3.2-64d831a142`, tarball SHA-256 `318df52493131ce35bd1374ce84a57e354c1f9dcab42c999d68d4a4a6cc211cf` — reemplazado por `cb10dc36c6` tras el cierre final de defectos residuales.)*

---

## 2. Verificaciones de Contenedor Ejecutadas

1. **Integridad tarball:** `sha256sum -c michi-micro-server-r1.7.3.2-cb10dc36c6-amd64.tar.sha256` + `docker load -i` — **PASS**.
2. **Labels OCI verificados:** `org.opencontainers.image.revision=cb10dc36c67da7e3058f7a5b623facec877bb714`, `org.michi.canonical=true`, `org.michi.link.contract_pin=c21692c8a47e6d141df8d3a26fed619a1cc531ff`, `Architecture=amd64` — **PASS**.
3. **Runtime / Arranque en frío + Upgrade en vivo:** Upgrade desde `r1.7.3.2-64d831a142` → `r1.7.3.2-cb10dc36c6` preservando `/config`, SQLite, identidad Michi (`michi_id`, `public_key`, `michi_home_id`, `server_id`) y `tls_spki_sha256` — **PASS**.
4. **Endpoints y matriz WSS/CSWSH en contenedor vivo:** `/health/ready` (HTTP+HTTPS), `/api/v1/server/info` (`commit == cb10dc36c67da7e3058f7a5b623facec877bb714`), `/api/v1/aircat/status` (401 sin auth, 200 con auth HTTPS), `/api/v1/events/sse` (`200 text/event-stream`), `/api/v1/events` WSS (same-origin HTTPS `101`, cross-origin `403 CSWSH_ORIGIN_MISMATCH`, `http://` sobre HTTPS `403 CSWSH_ORIGIN_MISMATCH`, cookie válida + Bearer inválido + cross-origin `401` sin fallback a cookie), y `/api/v1/discovery/status` (`ready: true`) — **PASS**.
5. **Rollback seguro recomendado (`--mode container-only`):** Conserva SQLite vivo (`/config/michi.db`), preservando revocaciones Home, cambios de rol y seriales monotónicos ocurridos tras el upgrade (política explícita en `scripts/zimaos_rollback_r1731_docker_run.sh`).
