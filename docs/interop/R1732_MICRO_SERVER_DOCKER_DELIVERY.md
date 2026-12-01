# Michi Micro Server — R1.7.3.2 Docker Delivery & Provenance Manifest

- **Serie:** `r1.7.3.2`
- **Arquitectura:** `linux/amd64`
- **Script canónico utilizado:** `bash scripts/build_r17_release_image.sh --series r1.7.3.2 --export-tar --expected-sha 64d831a1425ae7dfeb70c2094a0172502c9984f9`
- **Estado de procedencia:** `canonical: true`, `dirty_reasons: []`, `binary_reproducibility: source_provenance_canonical_only`
- **Publicación GHCR:** **`published_to_ghcr: false`**, **`published_repo_digest: null`** (NO publicada en GHCR)

---

## 1. Hashes y Digests Reales (Sin Conflación)

Fuente canónica: `target/release-evidence/r1732-image-manifest.json`

| Campo | Valor Exacto |
|---|---|
| `image_tag` | `michi-micro-server:r1.7.3.2-64d831a142` |
| `git_revision` | `64d831a1425ae7dfeb70c2094a0172502c9984f9` |
| `michi_link_contract_pin` | `c21692c8a47e6d141df8d3a26fed619a1cc531ff` |
| `contract_version` | `v1+r1.7.2+ml006-locked` |
| `package_version` | `1.0.0-rc.4` |
| `architecture` | `amd64` |
| `base_builder_image` | `rust:1.96.0-bookworm` |
| `base_runtime_image` | `debian:bookworm-slim` |
| `built_at_utc` | `2026-12-01T00:06:04Z` |
| `image_id` | `sha256:56134e4f06e3488ed8c0a7a128ac5339a528cf4c053a28f9f567f3541fd69349` |
| `oci_manifest_or_index_digest` | `sha256:56134e4f06e3488ed8c0a7a128ac5339a528cf4c053a28f9f567f3541fd69349` |
| `oci_config_digest` | `sha256:4bdf76ae11c8ca3bff0b6a73cd11adef410c0ff9d72beeb78210b63a8858d6df` |
| `published_repo_digest` | `null` (`published_to_ghcr: false`) |
| `size_bytes` (imagen descomprimida) | `838736173` |
| `oci_tarball` | `target/release-evidence/michi-micro-server-r1.7.3.2-64d831a142-amd64.tar` |
| `oci_tarball_size_bytes` | `224882176` |
| `oci_tarball_sha256` | `318df52493131ce35bd1374ce84a57e354c1f9dcab42c999d68d4a4a6cc211cf` |
| `oci_tarball_sha256_file` | `target/release-evidence/michi-micro-server-r1.7.3.2-64d831a142-amd64.tar.sha256` |

---

## 2. Verificaciones de Contenedor Ejecutadas

1. **Integridad tarball:** `sha256sum -c michi-micro-server-r1.7.3.2-64d831a142-amd64.tar.sha256` + `docker load -i` — **PASS**.
2. **Labels OCI verificados:** `org.opencontainers.image.revision=64d831a1425ae7dfeb70c2094a0172502c9984f9`, `org.michi.canonical=true`, `org.michi.link.contract_pin=c21692c8a47e6d141df8d3a26fed619a1cc531ff`, `Architecture=amd64` — **PASS**.
3. **Runtime / Arranque en frío + Upgrade en vivo:** Upgrade desde `r1.7.3.1-6b2dc75e02` → `r1.7.3.2-64d831a142` preservando `/config`, SQLite, identidad Michi (`michi_id`, `public_key`, `michi_home_id`, `server_id`) y `tls_spki_sha256` — **PASS**.
4. **Endpoints en contenedor vivo:** `/health/ready` (HTTP+HTTPS), `/api/v1/server/info` (`commit == 64d831a1425ae7dfeb70c2094a0172502c9984f9`), `/api/v1/aircat/status` (401 sin auth, 200 con auth HTTPS), `/api/v1/events/sse` (`200 text/event-stream`), `/api/v1/events` WSS (same-origin `101`, CSWSH cross-origin `403`), y `/api/v1/discovery/status` (`ready: true`) — **PASS**.
5. **Rollback en vivo:** `zimaos_rollback_r1731_docker_run.sh --mode full-with-config` restaurando imagen y `/config` previos — **PASS**.
