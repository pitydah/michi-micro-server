# Michi Micro Server — R1.7.3.2 Docker Delivery & Provenance Manifest (Stability Lock Frozen Candidate)

- **Serie:** `r1.7.3.2` (`R1.7.3.2 STABILITY LOCK KILLCRITIC`)
- **Estado del candidato:** **`FROZEN_CANDIDATE`**
- **Arquitectura:** `linux/amd64`
- **Script canónico utilizado:** `bash scripts/build_r17_release_image.sh --series r1.7.3.2 --export-tar --expected-sha d8b9aaafa64b78b347ea49a86d1515c9db75d760`
- **Estado de procedencia:** `canonical: true`, `dirty_reasons: []`, `binary_reproducibility: source_provenance_canonical_only`
- **CI remoto verificado sobre el mismo SHA:** GitHub Actions Run **`46766172279`** (**`23/23 PASS`**, 0 fallos, 3 publish skipped)
- **Publicación GHCR:** **`published_to_ghcr: false`**, **`published_repo_digest: null`** (NO publicada en GHCR)

---

## 1. Hashes y Digests Reales (Sin Conflación)

Fuente canónica: `target/release-evidence/r1732-image-manifest.json` (`schema: michi.release.image_manifest.v4`)

| Campo | Valor Exacto |
|---|---|
| `image_tag` | `michi-micro-server:r1.7.3.2-d8b9aaafa6` |
| `git_revision` | `d8b9aaafa64b78b347ea49a86d1515c9db75d760` |
| `michi_link_contract_pin` | `c21692c8a47e6d141df8d3a26fed619a1cc531ff` |
| `michi_link_gitlink` | `c21692c8a47e6d141df8d3a26fed619a1cc531ff` |
| `contract_version` | `v1+r1.7.2+ml006-locked` |
| `package_version` | `1.0.0-rc.4` |
| `architecture` | `amd64` |
| `base_builder_image` | `rust:1.96.0-bookworm` |
| `base_runtime_image` | `debian:bookworm-slim` |
| `built_at_utc` | `2026-12-01T23:04:34Z` |
| `image_id` | `sha256:48568dbed57a1b3c60e3e70a3635078a092808c008b3cd0dac05a2dd139e48ac` |
| `oci_manifest_or_index_digest` | `sha256:48568dbed57a1b3c60e3e70a3635078a092808c008b3cd0dac05a2dd139e48ac` |
| `oci_config_digest` | `sha256:263cb279e108b66c60838c4011328900f82eb428877c5826edb3262c98161a75` |
| `published_repo_digest` | `null` (`published_to_ghcr: false`) |
| `size_bytes` (imagen descomprimida) | `838849473` |
| `oci_tarball` | `/home/cristian/michi-micro-server/target/release-evidence/michi-micro-server-r1.7.3.2-d8b9aaafa6-amd64.tar` |
| `oci_tarball_size_bytes` | `224925696` |
| `oci_tarball_sha256` | `0e2cdc674e7f3bf28f70ef9363443fd4f8f7fe8ed44f75630cbe00c3f6d10754` |
| `oci_tarball_sha256_file` | `/home/cristian/michi-micro-server/target/release-evidence/michi-micro-server-r1.7.3.2-d8b9aaafa6-amd64.tar.sha256` |

### Artefactos Históricos Superados (NO USAR)

- **Superado:** `michi-micro-server:r1.7.3.2-cb10dc36c6` (`git_revision: cb10dc36c67da7e3058f7a5b623facec877bb714`, `image_id: sha256:d6704f689479c19f60219596ea721ae576ce21f591b4e8a8c4057a02ac6971c7`, tarball SHA-256 `811b648862378f891162151f63f314d8f9f889c28437ff40ff6c4daccf8a1f90`) — afectado por el fallo SQLite `517` (`SQLITE_BUSY_SNAPSHOT`) detectado en CI Run `46703467209`. Reemplazado definitivamente por **`michi-micro-server:r1.7.3.2-d8b9aaafa6`**.
- **Superado anterior:** `michi-micro-server:r1.7.3.2-64d831a142` (tarball SHA-256 `318df52493131ce35bd1374ce84a57e354c1f9dcab42c999d68d4a4a6cc211cf`).

---

## 2. Verificaciones de Contenedor Ejecutadas sobre `michi-micro-server:r1.7.3.2-d8b9aaafa6`

1. **Integridad tarball y procedencia OCI:**
   - `sha256sum -c michi-micro-server-r1.7.3.2-d8b9aaafa6-amd64.tar.sha256` → **OK**.
   - Labels OCI verificados: `org.opencontainers.image.revision=d8b9aaafa64b78b347ea49a86d1515c9db75d760`, `org.michi.canonical=true`, `org.michi.link.contract_pin=c21692c8a47e6d141df8d3a26fed619a1cc531ff`, `Architecture=amd64` — **PASS**.
2. **Upgrade en vivo + Rollback seguro (Fases F & O):**
   - Upgrade simulado ZimaOS con `scripts/zimaos_upgrade_r1731_docker_run.sh` desde `michi-micro-server:r1.7.3.2-cb10dc36c6` → `michi-micro-server:r1.7.3.2-d8b9aaafa6` (20 controles + SSE + preservación de `michi_id`, `michi_home_id`, `tls_spki_sha256`, `commit == d8b9aaafa64b78b347ea49a86d1515c9db75d760`) — **PASS**.
   - Revocación atómica Home + duplicado idempotente (versión 1 preservada, 4 tablas consistentes) + rollback seguro **`--mode container-only`** con `scripts/zimaos_rollback_r1731_docker_run.sh` preservando `home_revocations=1`, `home_members.revoked=1`, identidad y rechazo `403 MEMBER_REVOKED` — **PASS**.
3. **Laboratorios reproducibles en vivo (Fases G, H & I sobre la imagen congelada):**
   - `python3 scripts/r1732_opencode_lab_harness.py --mode verify --image michi-micro-server:r1.7.3.2-d8b9aaafa6` — **100% PASS**:
     - **Fase G (Michi Control con salida real):** `scripts/receiver_sim.py` pareado por Ed25519 Michi Trust V2 (`550e8400-e29b-41d4-a716-446655440000`) → `play/seek/pause/resume/next/volume(62)/queue(v1->v2)/stop` + eventos SSE (cero `NO_OUTPUT_SELECTED`).
     - **Fase H (AirCat adversarial):** `FLAC` (`3,402,072` B) y `MP3` (`1,002,357` B) SHA-256 bit-exacto (`transcoding=false`), aborto + reanudación `Range 206`, rechazo de replay, rechazo de intent expirado (`422`), revocación durante transferencia activa y detección TOCTOU de archivo (`409`).
     - **Fase I (SSE y resiliencia):** suscripción autenticada + evento real, corte TCP + reconexión, rotación de token R15-09 cerrando SSE previo, revocación en vivo cerrando SSE + rechazo de reconexión, y `docker restart` + resync preservando identidad y revocaciones.
