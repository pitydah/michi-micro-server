#!/usr/bin/env bash
# KILLCRITIC R1.7.1 — Immutable Clean-Tree Provenance OCI Release Builder (MS-010 / R171-06)
#
# Enforces strict provenance BEFORE invoking Docker build:
#   1. Clean Git checkout (no staged/unstaged modifications)
#   2. Zero untracked files relevant to the Docker build context
#   3. All Git submodules initialized
#   4. All Git submodules clean (no dirty files inside vendor/michi-link, etc.)
#   5. Submodule gitlink SHA == submodule HEAD SHA (no unrecorded submodule drift)
#   6. Contract version pinned & verified (vendor/michi-link/schemas/client-presence.schema.json)
#   7. Exact target Git SHA verification (optional --expected-sha <sha>)
#   8. Explicit target architecture recorded
#
# By default, builds ONLY canonical clean-tree images from a clean Git checkout.
# Experimental dirty working-tree builds require --allow-dirty-experimental and are
# tagged explicitly as `non-canonical` with `"canonical": false` in the manifest.
#
# Usage:
#   bash scripts/build_r17_release_image.sh [--rust-version 1.96.0] [--export-tar] [--expected-sha <sha>] [--allow-dirty-experimental]

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RUST_VERSION="1.96.0"
EXPORT_TAR=0
EXPECTED_SHA=""
ALLOW_DIRTY=0
RELEASE_SERIES="r1.7.1"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --rust-version) RUST_VERSION="$2"; shift 2 ;;
    --export-tar) EXPORT_TAR=1; shift ;;
    --expected-sha) EXPECTED_SHA="$2"; shift 2 ;;
    --allow-dirty-experimental) ALLOW_DIRTY=1; shift ;;
    *) echo "Unknown argument: $1" >&2; exit 1 ;;
  esac
done

echo "=== MS-010 Provenance Preflight (${RELEASE_SERIES}) ==="

GIT_SHA="$(git -C "${ROOT_DIR}" rev-parse HEAD)"
SHORT_SHA="$(git -C "${ROOT_DIR}" rev-parse --short=10 HEAD)"
PKG_VERSION="$(grep -m1 '^version = ' "${ROOT_DIR}/Cargo.toml" | sed -E 's/version = "([^"]+)"/\1/')"
HOST_ARCH="$(uname -m)"
BUILD_DATE="$(date -u +%Y-%m-%dT%H:%M:%SZ)"

if [[ -n "${EXPECTED_SHA}" && "${GIT_SHA}" != "${EXPECTED_SHA}" ]]; then
  echo "FAIL [MS-010]: HEAD (${GIT_SHA}) does not match --expected-sha (${EXPECTED_SHA})" >&2
  exit 1
fi

DIRTY_REASONS=()

# 1. Check tracked working tree modifications
if ! git -C "${ROOT_DIR}" diff --quiet || ! git -C "${ROOT_DIR}" diff --cached --quiet; then
  DIRTY_REASONS+=("tracked_working_tree_modified")
fi

# 2. Check untracked files relevant to Docker build context (respecting .gitignore / .dockerignore)
UNTRACKED="$(git -C "${ROOT_DIR}" ls-files --others --exclude-standard)"
if [[ -n "${UNTRACKED}" ]]; then
  DIRTY_REASONS+=("untracked_files_present_in_build_context")
fi

# 3, 4, 5. Check all submodules: initialized, clean, and gitlink == submodule HEAD
SUBMODULE_STATUS="$(git -C "${ROOT_DIR}" submodule status)"
while IFS= read -r line; do
  [[ -z "${line}" ]] && continue
  prefix="${line:0:1}"
  sub_path="$(echo "${line}" | awk '{print $2}')"
  if [[ "${prefix}" == "-" ]]; then
    echo "FAIL [MS-010]: Submodule '${sub_path}' is NOT initialized." >&2
    exit 1
  fi
  if [[ "${prefix}" == "+" ]]; then
    DIRTY_REASONS+=("submodule_gitlink_drift:${sub_path}")
  fi
  if [[ "${prefix}" == "U" ]]; then
    echo "FAIL [MS-010]: Submodule '${sub_path}' has merge conflicts." >&2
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
  echo "FAIL [MS-010]: vendor/michi-link is missing ML-006 schemas/client-presence.schema.json (contract version mismatch)." >&2
  exit 1
fi
CONTRACT_VERSION="v1+r1.7.1+ml006"

IS_CANONICAL=true
if [[ "${#DIRTY_REASONS[@]}" -gt 0 ]]; then
  IS_CANONICAL=false
  if [[ "${ALLOW_DIRTY}" -ne 1 ]]; then
    echo "FAIL [MS-010]: Refusing to build a canonical OCI image from a dirty/non-reproducible working tree!" >&2
    printf '  - %s\n' "${DIRTY_REASONS[@]}" >&2
    echo "Commit/clean all changes first, or pass --allow-dirty-experimental to build an explicitly tagged non-canonical image." >&2
    exit 1
  fi
  echo "WARNING [MS-010]: Building EXPERIMENTAL NON-CANONICAL image from dirty working tree:" >&2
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

# Prevent silently overwriting an existing local tag with a different image
if docker image inspect "${IMAGE_TAG}" >/dev/null 2>&1; then
  EXISTING_REV="$(docker image inspect --format '{{index .Config.Labels "org.opencontainers.image.revision"}}' "${IMAGE_TAG}" || true)"
  EXISTING_CANON="$(docker image inspect --format '{{index .Config.Labels "org.michi.canonical"}}' "${IMAGE_TAG}" || true)"
  if [[ "${EXISTING_REV}" != "${GIT_SHA}" || "${EXISTING_CANON}" != "${IS_CANONICAL}" ]]; then
    echo "FAIL [MS-010]: Tag '${IMAGE_TAG}' already exists locally with different provenance (rev=${EXISTING_REV}, canonical=${EXISTING_CANON}). Refusing silent tag reuse." >&2
    exit 1
  fi
fi

# Build from a clean temporary git archive worktree when canonical so Docker context
# is provably 100% identical to committed Git HEAD + committed submodule trees!
BUILD_CONTEXT="${ROOT_DIR}"
TMP_CONTEXT=""
cleanup() {
  if [[ -n "${TMP_CONTEXT}" && -d "${TMP_CONTEXT}" ]]; then
    rm -rf "${TMP_CONTEXT}"
  fi
}
trap cleanup EXIT

if [[ "${IS_CANONICAL}" == "true" ]]; then
  TMP_CONTEXT="$(mktemp -d /tmp/michi-r171-clean-context.XXXXXX)"
  echo "Materializing clean canonical build context from committed HEAD (${GIT_SHA})..."
  git -C "${ROOT_DIR}" archive --format=tar HEAD | tar -x -C "${TMP_CONTEXT}"
  for sub in vendor/michi-link vendor/michi-music-stream; do
    if [[ -d "${ROOT_DIR}/${sub}/.git" || -f "${ROOT_DIR}/${sub}/.git" ]]; then
      mkdir -p "${TMP_CONTEXT}/${sub}"
      git -C "${ROOT_DIR}/${sub}" archive --format=tar HEAD | tar -x -C "${TMP_CONTEXT}/${sub}"
    fi
  done
  BUILD_CONTEXT="${TMP_CONTEXT}"
fi

echo "Building OCI image: ${IMAGE_TAG}"
echo "  canonical         : ${IS_CANONICAL}"
echo "  git_revision      : ${GIT_SHA}"
echo "  michi_link_pin    : ${LINK_HEAD}"
echo "  contract_version  : ${CONTRACT_VERSION}"
echo "  package_version   : ${PKG_VERSION}"
echo "  host_arch         : ${HOST_ARCH}"
echo "  build_date_utc    : ${BUILD_DATE}"
echo "  rust_builder      : rust:${RUST_VERSION}-bookworm"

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
REPO_DIGEST="$(docker image inspect --format '{{if .RepoDigests}}{{index .RepoDigests 0}}{{end}}' "${IMAGE_TAG}")"

EVIDENCE_DIR="${ROOT_DIR}/target/release-evidence"
mkdir -p "${EVIDENCE_DIR}"

TAR_PATH=""
TAR_SHA256=""
if [[ "${EXPORT_TAR}" -eq 1 ]]; then
  if [[ "${IS_CANONICAL}" == "true" ]]; then
    TAR_PATH="${EVIDENCE_DIR}/michi-micro-server-${RELEASE_SERIES}-${SHORT_SHA}-${IMAGE_ARCH}.tar"
  else
    TAR_PATH="${EVIDENCE_DIR}/michi-micro-server-${RELEASE_SERIES}-${SHORT_SHA}-non-canonical-${IMAGE_ARCH}.tar"
  fi
  docker save -o "${TAR_PATH}" "${IMAGE_TAG}"
  TAR_SHA256="$(sha256sum "${TAR_PATH}" | awk '{print $1}')"
fi

REPO_DIGEST_JSON="null"
if [[ -n "${REPO_DIGEST}" ]]; then
  REPO_DIGEST_JSON="\"${REPO_DIGEST}\""
fi

DIRTY_JSON="[]"
if [[ "${#DIRTY_REASONS[@]}" -gt 0 ]]; then
  DIRTY_JSON="$(python3 -c 'import json,sys; print(json.dumps(sys.argv[1:]))' "${DIRTY_REASONS[@]}")"
fi

MANIFEST_PATH="${EVIDENCE_DIR}/r171-image-manifest.json"
cat > "${MANIFEST_PATH}" <<EOF
{
  "schema": "michi.release.image_manifest.v2",
  "release_series": "${RELEASE_SERIES}",
  "canonical": ${IS_CANONICAL},
  "dirty_reasons": ${DIRTY_JSON},
  "image_tag": "${IMAGE_TAG}",
  "image_id": "${IMAGE_ID}",
  "repo_digest": ${REPO_DIGEST_JSON},
  "note_digest_distinction": "image_id is the local Docker config SHA-256; repo_digest is null until published to an OCI registry (GHCR).",
  "architecture": "${IMAGE_ARCH}",
  "size_bytes": ${IMAGE_SIZE},
  "git_revision": "${GIT_SHA}",
  "michi_link_contract_pin": "${LINK_HEAD}",
  "michi_link_gitlink": "${LINK_GITLINK}",
  "contract_version": "${CONTRACT_VERSION}",
  "package_version": "${PKG_VERSION}",
  "rust_builder": "rust:${RUST_VERSION}-bookworm",
  "built_at_utc": "${BUILD_DATE}",
  "published_to_ghcr": false,
  "oci_tarball": "${TAR_PATH}",
  "oci_tarball_sha256": "${TAR_SHA256}"
}
EOF

echo ""
echo "✅ Built ${RELEASE_SERIES} OCI image (canonical=${IS_CANONICAL}):"
cat "${MANIFEST_PATH}"
