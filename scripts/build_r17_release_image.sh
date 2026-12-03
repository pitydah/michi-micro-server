#!/usr/bin/env bash
# KILLCRITIC R1.7.2 — Immutable Clean-Tree Provenance OCI Release Builder (MS-010 / R172-10)
#
# Enforces strict provenance BEFORE invoking Docker build:
#   1. Clean Git checkout (no staged/unstaged modifications)
#   2. Zero untracked files relevant to the Docker build context
#   3. Cargo.lock present and clean
#   4. ALL Git submodules recursively initialized (`git submodule status --recursive`)
#   5. ALL Git submodules recursively clean & gitlink == submodule HEAD
#   6. Contract version pinned & verified (`vendor/michi-link/schemas/client-presence.schema.json`)
#   7. Exact target Git SHA verification (`--expected-sha <sha>`)
#   8. Clean build context materialized via `git archive HEAD` + recursive submodule archives
#   9. Safe JSON manifest emitted via Python `json.dumps` (no shell interpolation)
#  10. Companion `.tar.sha256` file emitted when `--export-tar` is passed
#
# Reproducibility Honesty:
#   Guarantees CANONICAL SOURCE PROVENANCE (code compiled strictly from committed HEAD +
#   exact submodule commits + Cargo.lock). Does NOT claim bit-for-bit deterministic binary/OCI
#   layer hashes across rebuilds (`binary_reproducibility: "source_provenance_canonical_only"`).
#
# Usage:
#   bash scripts/build_r17_release_image.sh [--series r1.7.2] [--rust-version 1.96.0] [--export-tar] [--expected-sha <sha>] [--allow-dirty-experimental]

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RUST_VERSION="1.96.0"
EXPORT_TAR=0
EXPECTED_SHA=""
ALLOW_DIRTY=0
RELEASE_SERIES="r1.7.3.1"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --series) RELEASE_SERIES="$2"; shift 2 ;;
    --rust-version) RUST_VERSION="$2"; shift 2 ;;
    --export-tar) EXPORT_TAR=1; shift ;;
    --expected-sha) EXPECTED_SHA="$2"; shift 2 ;;
    --allow-dirty-experimental) ALLOW_DIRTY=1; shift ;;
    *) echo "Unknown argument: $1" >&2; exit 1 ;;
  esac
done

echo "=== MS-010 / R172-10 Provenance Preflight (${RELEASE_SERIES}) ==="

GIT_SHA="$(git -C "${ROOT_DIR}" rev-parse HEAD)"
SHORT_SHA="$(git -C "${ROOT_DIR}" rev-parse --short=10 HEAD)"
PKG_VERSION="$(grep -m1 '^version = ' "${ROOT_DIR}/Cargo.toml" | sed -E 's/version = "([^"]+)"/\1/')"
HOST_ARCH="$(uname -m)"
BUILD_DATE="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

if [[ -n "${EXPECTED_SHA}" && "${GIT_SHA}" != "${EXPECTED_SHA}" ]]; then
  echo "FAIL [R172-10]: HEAD (${GIT_SHA}) does not match --expected-sha (${EXPECTED_SHA})" >&2
  exit 1
fi

if [[ ! -f "${ROOT_DIR}/Cargo.lock" ]]; then
  echo "FAIL [R172-10]: Cargo.lock is missing." >&2
  exit 1
fi

DIRTY_REASONS=()

# 1. Check tracked working tree modifications
if ! git -C "${ROOT_DIR}" diff --quiet || ! git -C "${ROOT_DIR}" diff --cached --quiet; then
  DIRTY_REASONS+=("tracked_working_tree_modified")
fi

# 2. Check untracked files relevant to Docker build context
UNTRACKED="$(git -C "${ROOT_DIR}" ls-files --others --exclude-standard)"
if [[ -n "${UNTRACKED}" ]]; then
  DIRTY_REASONS+=("untracked_files_present_in_build_context")
fi

# 3, 4, 5. Dynamically inspect ALL submodules recursively (zero hardcoded list!)
SUBMODULE_PATHS=()
SUBMODULE_STATUS="$(git -C "${ROOT_DIR}" submodule status --recursive)"
while IFS= read -r line; do
  [[ -z "${line}" ]] && continue
  prefix="${line:0:1}"
  sub_path="$(echo "${line}" | awk '{print $2}')"
  SUBMODULE_PATHS+=("${sub_path}")
  if [[ "${prefix}" == "-" ]]; then
    echo "FAIL [R172-10]: Submodule '${sub_path}' is NOT initialized." >&2
    exit 1
  fi
  if [[ "${prefix}" == "+" ]]; then
    DIRTY_REASONS+=("submodule_gitlink_drift:${sub_path}")
  fi
  if [[ "${prefix}" == "U" ]]; then
    echo "FAIL [R172-10]: Submodule '${sub_path}' has merge conflicts." >&2
    exit 1
  fi
  SUB_DIRTY="$(git -C "${ROOT_DIR}/${sub_path}" status --porcelain)"
  if [[ -n "${SUB_DIRTY}" ]]; then
    DIRTY_REASONS+=("submodule_dirty:${sub_path}")
  fi
done <<< "${SUBMODULE_STATUS}"

# 6. Verify exact Michi Link gitlink == submodule HEAD and ML-006 schema presence
LINK_GITLINK="$(git -C "${ROOT_DIR}" ls-tree HEAD vendor/michi-link | awk '{print $3}')"
LINK_HEAD="$(git -C "${ROOT_DIR}/vendor/michi-link" rev-parse HEAD)"
if [[ -z "${LINK_GITLINK}" || "${LINK_GITLINK}" != "${LINK_HEAD}" ]]; then
  DIRTY_REASONS+=("michi_link_gitlink_mismatch:${LINK_GITLINK}!=${LINK_HEAD}")
fi
if [[ ! -f "${ROOT_DIR}/vendor/michi-link/schemas/client-presence.schema.json" ]]; then
  echo "FAIL [R172-10]: vendor/michi-link missing schemas/client-presence.schema.json." >&2
  exit 1
fi
CONTRACT_VERSION="v1+r1.7.2+ml006-locked"

IS_CANONICAL="true"
if [[ "${#DIRTY_REASONS[@]}" -gt 0 ]]; then
  IS_CANONICAL="false"
  if [[ "${ALLOW_DIRTY}" -ne 1 ]]; then
    echo "FAIL [R172-10]: Refusing to build a canonical OCI image from a dirty/non-reproducible working tree!" >&2
    printf '  - %s\n' "${DIRTY_REASONS[@]}" >&2
    echo "Commit/clean all changes first, or pass --allow-dirty-experimental for a non-canonical tag." >&2
    exit 1
  fi
  echo "WARNING [R172-10]: Building EXPERIMENTAL NON-CANONICAL image from dirty working tree:" >&2
  printf '  - %s\n' "${DIRTY_REASONS[@]}" >&2
fi

if [[ "${IS_CANONICAL}" == "true" ]]; then
  IMAGE_TAG="michi-micro-server:${RELEASE_SERIES}-${SHORT_SHA}"
  RELEASE_STAGE="${RELEASE_SERIES}-canonical"
else
  DIRTY_STAMP="$(date -u +%Y%m%d%H%M%S)"
  IMAGE_TAG="michi-micro-server:${RELEASE_SERIES}-${SHORT_SHA}-non-canonical-${DIRTY_STAMP}"
  RELEASE_STAGE="${RELEASE_SERIES}-non-canonical-experimental"
fi

# Immutability guard: if canonical tag already exists locally, verify ALL provenance labels!
if docker image inspect "${IMAGE_TAG}" >/dev/null 2>&1; then
  EXISTING_REV="$(docker image inspect --format '{{index .Config.Labels "org.opencontainers.image.revision"}}' "${IMAGE_TAG}" || true)"
  EXISTING_PIN="$(docker image inspect --format '{{index .Config.Labels "org.michi.link.contract_pin"}}' "${IMAGE_TAG}" || true)"
  EXISTING_CANON="$(docker image inspect --format '{{index .Config.Labels "org.michi.canonical"}}' "${IMAGE_TAG}" || true)"
  if [[ "${EXISTING_REV}" != "${GIT_SHA}" || "${EXISTING_PIN}" != "${LINK_HEAD}" || "${EXISTING_CANON}" != "${IS_CANONICAL}" ]]; then
    echo "FAIL [R172-10]: Tag '${IMAGE_TAG}' already exists locally with different provenance (rev=${EXISTING_REV}, pin=${EXISTING_PIN}, canonical=${EXISTING_CANON}). Refusing silent overwrite." >&2
    exit 1
  fi
fi

# Materialize clean canonical build context from committed Git HEAD + ALL recursive submodules
BUILD_CONTEXT="${ROOT_DIR}"
TMP_CONTEXT=""
cleanup() {
  if [[ -n "${TMP_CONTEXT}" && -d "${TMP_CONTEXT}" ]]; then
    rm -rf "${TMP_CONTEXT}"
  fi
}
trap cleanup EXIT

if [[ "${IS_CANONICAL}" == "true" ]]; then
  TMP_CONTEXT="$(mktemp -d /tmp/michi-r172-clean-context.XXXXXX)"
  echo "Materializing clean canonical build context from committed HEAD (${GIT_SHA}) + ${#SUBMODULE_PATHS[@]} submodule(s)..."
  git -C "${ROOT_DIR}" archive --format=tar HEAD | tar -x -C "${TMP_CONTEXT}"
  for sub in "${SUBMODULE_PATHS[@]}"; do
    mkdir -p "${TMP_CONTEXT}/${sub}"
    git -C "${ROOT_DIR}/${sub}" archive --format=tar HEAD | tar -x -C "${TMP_CONTEXT}/${sub}"
  done
  BUILD_CONTEXT="${TMP_CONTEXT}"
fi

BASE_BUILDER="rust:${RUST_VERSION}-bookworm"
BASE_RUNTIME="debian:bookworm-slim"

echo "Building OCI image: ${IMAGE_TAG}"
echo "  canonical         : ${IS_CANONICAL}"
echo "  git_revision      : ${GIT_SHA}"
echo "  michi_link_pin    : ${LINK_HEAD}"
echo "  contract_version  : ${CONTRACT_VERSION}"
echo "  package_version   : ${PKG_VERSION}"
echo "  host_arch         : ${HOST_ARCH}"
echo "  build_date_utc    : ${BUILD_DATE}"
echo "  rust_builder      : ${BASE_BUILDER}"

docker build \
  --build-arg "RUST_VERSION=${RUST_VERSION}" \
  --build-arg "MICHI_BUILD_COMMIT=${GIT_SHA}" \
  --label "org.opencontainers.image.revision=${GIT_SHA}" \
  --label "org.opencontainers.image.created=${BUILD_DATE}" \
  --label "org.opencontainers.image.version=${PKG_VERSION}" \
  --label "org.opencontainers.image.source=https://github.com/pitydah/michi-micro-server" \
  --label "org.michi.link.contract_pin=${LINK_HEAD}" \
  --label "org.michi.link.contract_version=${CONTRACT_VERSION}" \
  --label "org.michi.release_stage=${RELEASE_STAGE}" \
  --label "org.michi.canonical=${IS_CANONICAL}" \
  -t "${IMAGE_TAG}" \
  "${BUILD_CONTEXT}"

IMAGE_ID="$(docker image inspect --format '{{.Id}}' "${IMAGE_TAG}")"
IMAGE_ARCH="$(docker image inspect --format '{{.Architecture}}' "${IMAGE_TAG}")"
IMAGE_SIZE="$(docker image inspect --format '{{.Size}}' "${IMAGE_TAG}")"

EVIDENCE_DIR="${ROOT_DIR}/target/release-evidence"
mkdir -p "${EVIDENCE_DIR}"

TAR_PATH=""
TAR_SHA256=""
TAR_SHA256_FILE=""
if [[ "${EXPORT_TAR}" -eq 1 ]]; then
  if [[ "${IS_CANONICAL}" == "true" ]]; then
    TAR_PATH="${EVIDENCE_DIR}/michi-micro-server-${RELEASE_SERIES}-${SHORT_SHA}-${IMAGE_ARCH}.tar"
  else
    TAR_PATH="${EVIDENCE_DIR}/michi-micro-server-${RELEASE_SERIES}-${SHORT_SHA}-non-canonical-${IMAGE_ARCH}.tar"
  fi
  docker save -o "${TAR_PATH}" "${IMAGE_TAG}"
  TAR_SHA256="$(sha256sum "${TAR_PATH}" | awk '{print $1}')"
  TAR_SHA256_FILE="${TAR_PATH}.sha256"
  (cd "${EVIDENCE_DIR}" && sha256sum "$(basename "${TAR_PATH}")" > "${TAR_SHA256_FILE}")
fi

SERIES_SLUG="${RELEASE_SERIES//./}"
MANIFEST_PATH="${EVIDENCE_DIR}/${SERIES_SLUG}-image-manifest.json"

python3 - "${MANIFEST_PATH}" \
  "${RELEASE_SERIES}" \
  "${IS_CANONICAL}" \
  "${IMAGE_TAG}" \
  "${IMAGE_ID}" \
  "${IMAGE_ARCH}" \
  "${IMAGE_SIZE}" \
  "${GIT_SHA}" \
  "${LINK_HEAD}" \
  "${LINK_GITLINK}" \
  "${CONTRACT_VERSION}" \
  "${PKG_VERSION}" \
  "${BASE_BUILDER}" \
  "${BASE_RUNTIME}" \
  "${BUILD_DATE}" \
  "${TAR_PATH}" \
  "${TAR_SHA256}" \
  "${TAR_SHA256_FILE}" \
  "${DIRTY_REASONS[@]}" <<'PY'
import json, os, sys, tarfile

(
    manifest_path, release_series, is_canonical_s, image_tag, image_id,
    image_arch, image_size_s, git_sha, link_head, link_gitlink,
    contract_version, pkg_version, base_builder, base_runtime,
    build_date, tar_path, tar_sha256, tar_sha256_file,
    *dirty_reasons
) = sys.argv[1:]

oci_manifest_digest = None
oci_config_digest = None
tar_size_bytes = None
if tar_path and os.path.isfile(tar_path):
    tar_size_bytes = os.path.getsize(tar_path)
    try:
        with tarfile.open(tar_path, "r") as tf:
            names = set(tf.getnames())
            if "index.json" in names:
                idx = json.load(tf.extractfile("index.json"))
                manifests = idx.get("manifests") or []
                if manifests:
                    oci_manifest_digest = manifests[0].get("digest")
            if "manifest.json" in names:
                dm = json.load(tf.extractfile("manifest.json"))
                if isinstance(dm, list) and dm:
                    cfg_name = dm[0].get("Config", "")
                    if cfg_name.startswith("blobs/sha256/"):
                        oci_config_digest = "sha256:" + cfg_name.split("/")[-1]
                    elif cfg_name.endswith(".json") and len(cfg_name) == 69:
                        oci_config_digest = "sha256:" + cfg_name[:-5]
    except Exception:
        pass

manifest = {
    "schema": "michi.release.image_manifest.v4",
    "release_series": release_series,
    "canonical": is_canonical_s == "true",
    "binary_reproducibility": "source_provenance_canonical_only",
    "reproducibility_note": "Code is materialized strictly via git archive HEAD + recursive submodule archives + Cargo.lock. Does not claim bit-for-bit deterministic OCI layer hashes across independent rebuilds.",
    "dirty_reasons": dirty_reasons,
    "image_tag": image_tag,
    "image_id": image_id,
    "oci_manifest_or_index_digest": oci_manifest_digest or image_id,
    "oci_config_digest": oci_config_digest,
    "published_repo_digest": None,
    "published_to_ghcr": False,
    "note_digest_distinction": "image_id / oci_manifest_or_index_digest identify the local OCI image index/manifest; oci_config_digest identifies the OCI image config blob; published_repo_digest stays null until explicitly authorized and pushed to GHCR.",
    "architecture": image_arch,
    "size_bytes": int(image_size_s),
    "base_builder_image": base_builder,
    "base_runtime_image": base_runtime,
    "git_revision": git_sha,
    "michi_link_contract_pin": link_head,
    "michi_link_gitlink": link_gitlink,
    "contract_version": contract_version,
    "package_version": pkg_version,
    "built_at_utc": build_date,
    "oci_tarball": tar_path or None,
    "oci_tarball_size_bytes": tar_size_bytes,
    "oci_tarball_sha256": tar_sha256 or None,
    "oci_tarball_sha256_file": tar_sha256_file or None,
}

with open(manifest_path, "w", encoding="utf-8") as f:
    json.dump(manifest, f, indent=2)
    f.write("\n")
PY

echo ""
echo "✅ Built ${RELEASE_SERIES} OCI image (canonical=${IS_CANONICAL}):"
cat "${MANIFEST_PATH}"
