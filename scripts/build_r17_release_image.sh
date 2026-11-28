#!/usr/bin/env bash
# KILLCRITIC R1.7 — Immutable SHA-Tagged OCI Release Candidate Builder (R17-10)
#
# Builds a verifiable local OCI image directly from the current Git HEAD with
# complete OCI metadata labels, records digest + provenance JSON under
# target/release-evidence/, and optionally exports an offline-installable OCI
# tarball (--export-tar) for ZimaOS / Docker import WITHOUT pushing to GHCR.
#
# Usage:
#   bash scripts/build_r17_release_image.sh [--rust-version 1.96.0] [--export-tar]

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RUST_VERSION="1.96.0"
EXPORT_TAR=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --rust-version) RUST_VERSION="$2"; shift 2 ;;
    --export-tar) EXPORT_TAR=1; shift ;;
    *) echo "Unknown argument: $1" >&2; exit 1 ;;
  esac
done

GIT_SHA="$(git -C "${ROOT_DIR}" rev-parse HEAD)"
SHORT_SHA="$(git -C "${ROOT_DIR}" rev-parse --short=10 HEAD)"
LINK_SHA="$(git -C "${ROOT_DIR}/vendor/michi-link" rev-parse HEAD)"
BUILD_DATE="$(date -u +%Y-%m-%dT%H:%M:%SZ)"
PKG_VERSION="$(grep -m1 '^version = ' "${ROOT_DIR}/Cargo.toml" | sed -E 's/version = "([^"]+)"/\1/')"
ARCH="$(uname -m)"
IMAGE_TAG="michi-micro-server:r1.7-lab-${SHORT_SHA}"

echo "Building immutable R1.7 OCI image: ${IMAGE_TAG}"
echo "  git_revision      : ${GIT_SHA}"
echo "  michi_link_pin    : ${LINK_SHA}"
echo "  package_version   : ${PKG_VERSION}"
echo "  build_date_utc    : ${BUILD_DATE}"
echo "  rust_builder      : rust:${RUST_VERSION}-bookworm"

docker build \
  --build-arg "RUST_VERSION=${RUST_VERSION}" \
  --build-arg "MICHI_BUILD_COMMIT=${GIT_SHA}" \
  --label "org.opencontainers.image.revision=${GIT_SHA}" \
  --label "org.opencontainers.image.created=${BUILD_DATE}" \
  --label "org.opencontainers.image.version=${PKG_VERSION}" \
  --label "org.michi.link.contract_pin=${LINK_SHA}" \
  --label "org.michi.release_stage=r1.7-release-candidate" \
  -t "${IMAGE_TAG}" \
  "${ROOT_DIR}"

IMAGE_ID="$(docker image inspect --format '{{.Id}}' "${IMAGE_TAG}")"
IMAGE_ARCH="$(docker image inspect --format '{{.Architecture}}' "${IMAGE_TAG}")"
IMAGE_SIZE="$(docker image inspect --format '{{.Size}}' "${IMAGE_TAG}")"

EVIDENCE_DIR="${ROOT_DIR}/target/release-evidence"
mkdir -p "${EVIDENCE_DIR}"

TAR_PATH=""
TAR_SHA256=""
if [[ "${EXPORT_TAR}" -eq 1 ]]; then
  TAR_PATH="${EVIDENCE_DIR}/michi-micro-server-r1.7-${SHORT_SHA}-${IMAGE_ARCH}.tar"
  docker save -o "${TAR_PATH}" "${IMAGE_TAG}"
  TAR_SHA256="$(sha256sum "${TAR_PATH}" | awk '{print $1}')"
fi

MANIFEST_PATH="${EVIDENCE_DIR}/r17-image-manifest.json"
cat > "${MANIFEST_PATH}" <<EOF
{
  "image_tag": "${IMAGE_TAG}",
  "image_id": "${IMAGE_ID}",
  "architecture": "${IMAGE_ARCH}",
  "size_bytes": ${IMAGE_SIZE},
  "git_revision": "${GIT_SHA}",
  "michi_link_contract_pin": "${LINK_SHA}",
  "package_version": "${PKG_VERSION}",
  "built_at_utc": "${BUILD_DATE}",
  "published_to_ghcr": false,
  "oci_tarball": "${TAR_PATH}",
  "oci_tarball_sha256": "${TAR_SHA256}"
}
EOF

echo ""
echo "✅ Built immutable R1.7 OCI image:"
cat "${MANIFEST_PATH}"
