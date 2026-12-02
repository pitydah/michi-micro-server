# Michi Micro Server — R1.7.3.2 Docker Delivery & Provenance Manifest (`FROZEN_CANDIDATE` Preserved)

- **Serie:** `r1.7.3.2` (`R1.7.3.2 STABILITY LOCK` + `FREEZE GUARD & DEPLOYMENT READINESS`)
- **Estado del candidato:** **`FROZEN_CANDIDATE`** *(preservado intacto — cero reconstrucción innecesaria, cero cambios en `apps/`, `crates/`, `vendor/`, `Cargo.toml`, `Cargo.lock`, `Dockerfile`, `entrypoint.sh`)*
- **Arquitectura:** `linux/amd64`
- **Script canónico utilizado:** `bash scripts/build_r17_release_image.sh --series r1.7.3.2 --export-tar --expected-sha d8b9aaafa64b78b347ea49a86d1515c9db75d760`
- **Estado de procedencia:** `canonical: true`, `dirty_reasons: []`, `binary_reproducibility: source_provenance_canonical_only`
- **CI remoto verificado sobre el mismo SHA:** GitHub Actions Run **`46766172279`** (**`23/23 PASS`**, 0 fallos, 3 publish skipped)
- **SHA del arnés de laboratorio (`LAB_ONLY`, externo al binario OCI):** `b8d74848bd06710829601c83d072ffe274143a2d`
- **Publicación GHCR:** **`published_to_ghcr: false`**, **`published_repo_digest: null`** (NO publicada en GHCR)

---

## 1. Hashes y Digests Reales (Sin Conflación)

Fuente canónica: `target/release-evidence/r1732-image-manifest.json` (`schema: michi.release.image_manifest.v4`)

| Campo | Valor Exacto |
|---|---|
| `image_tag` | `michi-micro-server:r1.7.3.2-d8b9aaafa6` |
| `git_revision` (`server_functional_sha`) | `d8b9aaafa64b78b347ea49a86d1515c9db75d760` |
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

- **Histórico superado:** `michi-micro-server:r1.7.3.2-cb10dc36c6` (`git_revision: cb10dc36c67da7e3058f7a5b623facec877bb714`, tarball SHA-256 `811b648862378f891162151f63f314d8f9f889c28437ff40ff6c4daccf8a1f90`) — afectado por el fallo histórico SQLite `517` en CI `46703467209`.
- **Histórico superado anterior:** `michi-micro-server:r1.7.3.2-64d831a142` (tarball SHA-256 `318df52493131ce35bd1374ce84a57e354c1f9dcab42c999d68d4a4a6cc211cf`).

---

## 2. Verificaciones de Contenedor Ejecutadas sobre `michi-micro-server:r1.7.3.2-d8b9aaafa6`

1. **Integridad tarball y procedencia OCI:** `sha256sum -c michi-micro-server-r1.7.3.2-d8b9aaafa6-amd64.tar.sha256` → **OK**; labels OCI verificados (`revision=d8b9aaafa6...`, `canonical=true`, `contract_pin=c21692c8...`, `amd64`) — **PASS**.
2. **Contención SQLite prolongada en contenedor vivo (`scripts/r1732_sqlite_budget_verifier.py`):** `400 ms` (`200`, `432.5 ms`), `2.0 s` (`200`, `2035.0 ms`), `6.0 s` (`200`, `6040.2 ms`), `31.5 s` (`503 REVOCATION_STORE_UNAVAILABLE`, `Retry-After: 1`, `30,028.0 ms`, `0` parciales, `0` HTTP `400`), recuperación inmediata (`200`, `3.7 ms`), cancelación HTTP en espera `BEGIN IMMEDIATE` limpia y persistencia tras `docker restart` (`5/5`) — **PASS**.
3. **Arnés v2 completo (`scripts/r1732_opencode_lab_harness.py --mode verify`, `b8d74848`):** doble salida `standard`+`hifi`, `play/seek/pause/resume/next/volume/queue/stop`, `POST /api/v1/playback/handoff`, output switch, receiver fault offline/reset, proxy passthrough TLS TCP-drop + Range `206` resume, corte real mid-stream por revocación (`3145728B < 3402072B`), TOCTOU `409`+restore, SSE proxy TCP-drop/R15-09/revoke/`docker restart` preservando identidad — **100 % PASS**.
4. **Upgrade + Rollback en vivo:** `cb10dc36c6` → `d8b9aaafa6` (20 controles + SSE + identidad persistente) y rollback seguro `--mode container-only` preservando `home_revocations=1` y `403 MEMBER_REVOKED` — **PASS**.
