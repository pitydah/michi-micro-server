# Michi Micro Server — R1.7.3.1 Canonical OCI Release Delivery (`S731-12`, `S731-13`)

## 1. Provenance & Build Policy

- **Builder Script:** `scripts/build_r17_release_image.sh --series r1.7.3.1 --export-tar --expected-sha <FINAL_SHA>`
- **Target Architecture:** `linux/amd64` (native host build matching ZimaOS `192.168.31.69`)
- **Base Images:** `rust:1.96.0-bookworm` (builder) → `debian:bookworm-slim` (runtime)
- **Normative Michi Link Pin:** `c21692c8a47e6d141df8d3a26fed619a1cc531ff` (`v1+r1.7.2+ml006-locked`)
- **Clean-Tree Materialization:** `git archive HEAD` + recursive submodule archives (`vendor/michi-link`, `vendor/michi-music-stream`) + committed `Cargo.lock`
- **Reproducibility Policy:** `source_provenance_canonical_only` — guarantees exact source provenance from committed Git SHA and submodules; does **not** falsely claim bit-for-bit identical OCI layer hashes across independent rebuilds.
- **Publish Policy:** `published_to_ghcr: false`, `published_repo_digest: null` — local canonical OCI tarball delivery ONLY until explicit operator authorization to merge/tag/publish.

---

## 2. Digest & Identifier Semantics (Never Conflated)

Every generated `target/release-evidence/r1731-image-manifest.json` (`schema: michi.release.image_manifest.v4`) reports each identifier explicitly:

- `image_tag`: Canonical tag `michi-micro-server:r1.7.3.1-<10-char-sha>`
- `image_id`: Local Docker image ID (`docker image inspect --format '{{.Id}}'`)
- `oci_manifest_or_index_digest`: Digest from OCI tarball `index.json`
- `oci_config_digest`: Config blob SHA-256 from tarball `manifest.json`
- `oci_tarball_sha256`: SHA-256 of the `.tar` archive (matched by companion `.tar.sha256` verified via `sha256sum -c`)
- `published_repo_digest`: Explicitly `null` (not published to GHCR)

---

## 3. Canonical Artifact Output Location

All build artifacts are emitted strictly under `/home/cristian/michi-micro-server/target/release-evidence/` (gitignored, never leaving untracked build dirt in the repository):

1. `/home/cristian/michi-micro-server/target/release-evidence/michi-micro-server-r1.7.3.1-<SHORT_SHA>-amd64.tar`
2. `/home/cristian/michi-micro-server/target/release-evidence/michi-micro-server-r1.7.3.1-<SHORT_SHA>-amd64.tar.sha256`
3. `/home/cristian/michi-micro-server/target/release-evidence/r1731-image-manifest.json`

Exact post-commit SHA, tarball filename, SHA-256, `image_id`, `oci_manifest_or_index_digest`, `oci_config_digest`, remote GitHub Actions CI run ID, and real `docker run` R1.7.2 → R1.7.3.1 → R1.7.2 upgrade/rollback smoke evidence are recorded in `target/release-evidence/r1731-image-manifest.json` and the final R1.7.3.1 delivery report immediately after the final clean commit build.

---

## 4. Verification Checklist Executed Before Release Closure

1. `cargo fmt --all -- --check`
2. `cargo clippy --workspace --all-targets -- -D warnings`
3. `cargo test --workspace` (including `interop_r1_7_3_1_security_tests`, `interop_r1_7_3_pairing_recovery_tests`, `interop_r1_7_2_lockdown_tests`, `interop_r1_7_1_closure_tests`, `interop_r1_6_discovery_cert_tests`, `interop_r1_5_tests`, `aircat_tests`, `web_ui_integrity_tests`)
4. `python3 scripts/check_webui_action_contracts.py` (88 actions, 9 locales)
5. `python3 scripts/test_stream_contract_drift.py` (44 checks)
6. `pytest -v tests/e2e/test_zimaos_verifier.py tests/e2e/test_r173_pairing_browser_e2e.py` (Playwright + `zbarimg` + Kotlin policy)
7. `sh -n scripts/zimaos_upgrade_r1731_docker_run.sh scripts/zimaos_rollback_r1731_docker_run.sh`
8. Remote GitHub Actions CI workflow executed on exact final R1.7.3.1 commit SHA (`fix/r173-pairing-recovery`, zero merge to `main`, zero GHCR publish)
9. Canonical AMD64 OCI build + `sha256sum -c` + `docker load -i`
10. Real local `docker run` R1.7.2 (`michi-micro-server:r1.7.2-be9785cac5`) → R1.7.3.1 upgrade smoke (`S731-T22`) + real rollback back to R1.7.2 (`S731-T23`) using the exact delivered POSIX `sh` scripts and verified CA HTTPS (`--cacert`, zero `curl -k`, zero OpenSSL on target).
