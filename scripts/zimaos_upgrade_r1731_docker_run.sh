#!/bin/sh
# Michi Micro Server R1.7.3.1 — Real ZimaOS `docker run` Upgrade Script (S731-10 / S731-11)
#
# POSIX sh compatible (ZimaOS / Debian / Alpine / BusyBox).
# Zero Docker Compose requirement. Zero OpenSSL requirement. Zero `curl -k`.
# Zero secret/token/password output to stdout, stderr, or logs.
#
# Usage (as root on ZimaOS):
#   sh scripts/zimaos_upgrade_r1731_docker_run.sh \
#     --tar /DATA/AppData/michi-r1731-artifacts/michi-micro-server-r1.7.3.1-<sha>-amd64.tar \
#     --sha256 /DATA/AppData/michi-r1731-artifacts/michi-micro-server-r1.7.3.1-<sha>-amd64.tar.sha256 \
#     --manifest /DATA/AppData/michi-r1731-artifacts/r1731-image-manifest.json
#
# Optional overrides (defaults match physical ZimaOS lab 192.168.31.69):
#   --container <name>      (default: michi-micro-server-r172-lab)
#   --config-dir <path>     (default: /DATA/AppData/michi-r172-lab/config)
#   --cache-dir <path>      (default: /DATA/AppData/michi-r172-lab/cache)
#   --music-dir <path>      (default: /DATA/AppData/michi-r172-lab/music)
#   --ca-cert <path>        (default: /DATA/AppData/michi-r172-artifacts/ca.crt)
#   --backup-root <path>    (default: /DATA/AppData/michi-r172-lab/backups)
#   --http-port <port>      (default: 19090)
#   --https-port <port>     (default: 19443)
#   --https-host <host>     (default: 192.168.31.69)

set -eu

TAR_PATH=""
SHA_PATH=""
MANIFEST_PATH=""
CONTAINER_NAME="michi-micro-server-r172-lab"
CONFIG_DIR="/DATA/AppData/michi-r172-lab/config"
CACHE_DIR="/DATA/AppData/michi-r172-lab/cache"
MUSIC_DIR="/DATA/AppData/michi-r172-lab/music"
CA_CERT="/DATA/AppData/michi-r172-artifacts/ca.crt"
BACKUP_ROOT="/DATA/AppData/michi-r172-lab/backups"
HTTP_PORT="19090"
HTTPS_PORT="19443"
HTTPS_HOST="192.168.31.69"

while [ "$#" -gt 0 ]; do
  case "$1" in
    --tar) TAR_PATH="$2"; shift 2 ;;
    --sha256) SHA_PATH="$2"; shift 2 ;;
    --manifest) MANIFEST_PATH="$2"; shift 2 ;;
    --container) CONTAINER_NAME="$2"; shift 2 ;;
    --config-dir) CONFIG_DIR="$2"; shift 2 ;;
    --cache-dir) CACHE_DIR="$2"; shift 2 ;;
    --music-dir) MUSIC_DIR="$2"; shift 2 ;;
    --ca-cert) CA_CERT="$2"; shift 2 ;;
    --backup-root) BACKUP_ROOT="$2"; shift 2 ;;
    --http-port) HTTP_PORT="$2"; shift 2 ;;
    --https-port) HTTPS_PORT="$2"; shift 2 ;;
    --https-host) HTTPS_HOST="$2"; shift 2 ;;
    *)
      printf 'ERROR: unknown option: %s\n' "$1" >&2
      exit 1
      ;;
  esac
done

fail() {
  printf 'FAIL: %s\n' "$1" >&2
  exit 1
}

require_cmd() {
  command -v "$1" >/dev/null 2>&1 || fail "required command missing: $1"
}

require_cmd docker
require_cmd curl
require_cmd sha256sum
require_cmd awk
require_cmd sed
require_cmd grep

[ -n "${TAR_PATH}" ] && [ -f "${TAR_PATH}" ] || fail "exact --tar file is required and must exist"
[ -n "${SHA_PATH}" ] && [ -f "${SHA_PATH}" ] || fail "exact --sha256 file is required and must exist"
[ -n "${MANIFEST_PATH}" ] && [ -f "${MANIFEST_PATH}" ] || fail "exact --manifest file is required and must exist"
[ -f "${CA_CERT}" ] || fail "CA certificate not found at ${CA_CERT} (never fall back to curl -k)"
[ -d "${CONFIG_DIR}" ] || fail "config dir not found: ${CONFIG_DIR}"
[ -d "${CACHE_DIR}" ] || fail "cache dir not found: ${CACHE_DIR}"
[ -d "${MUSIC_DIR}" ] || fail "music dir not found: ${MUSIC_DIR}"

# Minimal JSON string/bool field extractor (POSIX awk/sed, zero jq/python/openssl dependency)
json_str() {
  file="$1"
  key="$2"
  sed -n 's/.*"'"${key}"'"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "${file}" | head -n 1
}

json_bool() {
  file="$1"
  key="$2"
  sed -n 's/.*"'"${key}"'"[[:space:]]*:[[:space:]]*\(true\|false\).*/\1/p' "${file}" | head -n 1
}

STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
WORKDIR="$(mktemp -d /tmp/michi-r1731-upgrade.XXXXXX)"
chmod 700 "${WORKDIR}"
COOKIE_JAR="${WORKDIR}/admin.cookies"
LOGIN_BODY="${WORKDIR}/login.json"

cleanup() {
  rm -rf "${WORKDIR}"
}
trap cleanup EXIT INT TERM

printf '=== [1/18] Verifying exact tarball SHA-256 ===\n'
ACTUAL_TAR_SHA="$(sha256sum "${TAR_PATH}" | awk '{print $1}')"
EXPECTED_FILE_SHA="$(awk '{print $1}' "${SHA_PATH}" | head -n 1)"
[ "${ACTUAL_TAR_SHA}" = "${EXPECTED_FILE_SHA}" ] || fail "SHA-256 mismatch: tar=${ACTUAL_TAR_SHA} file=${EXPECTED_FILE_SHA}"
printf 'OK: tarball sha256=%s\n' "${ACTUAL_TAR_SHA}"

printf '=== [2/18] Validating release manifest JSON ===\n'
MANIFEST_CANONICAL="$(json_bool "${MANIFEST_PATH}" "canonical")"
MANIFEST_ARCH="$(json_str "${MANIFEST_PATH}" "architecture")"
MANIFEST_SERIES="$(json_str "${MANIFEST_PATH}" "release_series")"
[ -n "${MANIFEST_SERIES}" ] || MANIFEST_SERIES="r1.7.3.x"
SERIES_TAG_SLUG="$(printf '%s' "${MANIFEST_SERIES}" | tr -cd 'a-zA-Z0-9')"
TARGET_IMAGE_TAG="$(json_str "${MANIFEST_PATH}" "image_tag")"
EXPECTED_COMMIT="$(json_str "${MANIFEST_PATH}" "git_revision")"
EXPECTED_LINK_PIN="$(json_str "${MANIFEST_PATH}" "michi_link_contract_pin")"
MANIFEST_TAR_SHA="$(json_str "${MANIFEST_PATH}" "oci_tarball_sha256")"

[ "${MANIFEST_CANONICAL}" = "true" ] || fail "refusing non-canonical manifest (canonical=${MANIFEST_CANONICAL})"
[ "${MANIFEST_ARCH}" = "amd64" ] || fail "manifest architecture must be amd64 (got ${MANIFEST_ARCH})"
[ -n "${TARGET_IMAGE_TAG}" ] || fail "manifest missing image_tag"
[ -n "${EXPECTED_COMMIT}" ] || fail "manifest missing git_revision"
[ "${MANIFEST_TAR_SHA}" = "${ACTUAL_TAR_SHA}" ] || fail "manifest oci_tarball_sha256 (${MANIFEST_TAR_SHA}) != tarball (${ACTUAL_TAR_SHA})"
printf 'OK: manifest tag=%s commit=%s arch=%s\n' "${TARGET_IMAGE_TAG}" "${EXPECTED_COMMIT}" "${MANIFEST_ARCH}"

printf '=== [3/18] Loading OCI image BEFORE stopping running service ===\n'
docker load -i "${TAR_PATH}" >/dev/null

printf '=== [4/18] Verifying loaded image architecture & OCI provenance labels ===\n'
LOADED_ARCH="$(docker image inspect --format '{{.Architecture}}' "${TARGET_IMAGE_TAG}")"
LOADED_REV="$(docker image inspect --format '{{index .Config.Labels "org.opencontainers.image.revision"}}' "${TARGET_IMAGE_TAG}")"
LOADED_CANON="$(docker image inspect --format '{{index .Config.Labels "org.michi.canonical"}}' "${TARGET_IMAGE_TAG}")"
LOADED_PIN="$(docker image inspect --format '{{index .Config.Labels "org.michi.link.contract_pin"}}' "${TARGET_IMAGE_TAG}")"
[ "${LOADED_ARCH}" = "amd64" ] || fail "loaded image arch=${LOADED_ARCH} != amd64"
[ "${LOADED_REV}" = "${EXPECTED_COMMIT}" ] || fail "loaded image revision=${LOADED_REV} != ${EXPECTED_COMMIT}"
[ "${LOADED_CANON}" = "true" ] || fail "loaded image canonical label=${LOADED_CANON} != true"
[ "${LOADED_PIN}" = "${EXPECTED_LINK_PIN}" ] || fail "loaded image contract_pin=${LOADED_PIN} != ${EXPECTED_LINK_PIN}"
printf 'OK: loaded OCI image verified (arch=%s rev=%s)\n' "${LOADED_ARCH}" "${LOADED_REV}"

printf '=== [5/18] Preserving previous image with explicit rollback tag ===\n'
docker inspect "${CONTAINER_NAME}" >/dev/null 2>&1 || fail "running container '${CONTAINER_NAME}' not found"
PREV_IMAGE_ID="$(docker inspect --format '{{.Image}}' "${CONTAINER_NAME}")"
PREV_IMAGE_NAME="$(docker inspect --format '{{.Config.Image}}' "${CONTAINER_NAME}")"
ROLLBACK_IMAGE_TAG="michi-micro-server:rollback-pre-${SERIES_TAG_SLUG}-${STAMP}"
docker tag "${PREV_IMAGE_ID}" "${ROLLBACK_IMAGE_TAG}"
printf 'OK: preserved previous image %s as %s\n' "${PREV_IMAGE_NAME}" "${ROLLBACK_IMAGE_TAG}"

printf '=== [6/18] Extracting container environment safely (0600, ZERO secret output) ===\n'
umask 077
mkdir -p "${BACKUP_ROOT}"
chmod 700 "${BACKUP_ROOT}"
BACKUP_SESSION_DIR="${BACKUP_ROOT}/pre-${SERIES_TAG_SLUG}-${STAMP}"
mkdir -p "${BACKUP_SESSION_DIR}"
chmod 700 "${BACKUP_SESSION_DIR}"

ENV_BACKUP_FILE="${BACKUP_SESSION_DIR}/container.env"
# Extract ONLY container env vars into a 0600 file; NEVER print them to stdout/stderr.
docker inspect --format '{{range .Config.Env}}{{println .}}{{end}}' "${CONTAINER_NAME}" \
  | awk 'NF > 0 && $0 !~ /^PATH=/ && $0 !~ /^HOME=/ && $0 !~ /^HOSTNAME=/' > "${ENV_BACKUP_FILE}"
chmod 600 "${ENV_BACKUP_FILE}"

# Read admin username/password silently for authenticated HTTPS AirCat verification (S731-11).
AUTH_USER="$(sed -n 's/^MICHI_AUTH_USERNAME=//p' "${ENV_BACKUP_FILE}" | head -n 1)"
AUTH_PASS="$(sed -n 's/^MICHI_AUTH_PASSWORD=//p' "${ENV_BACKUP_FILE}" | head -n 1)"
[ -n "${AUTH_USER}" ] || AUTH_USER="labadmin"

# Authenticated HTTPS /api/v1/aircat/status helper (S731-11: zero curl -k, zero token/password logs)
fetch_authenticated_aircat_status() {
  out_file="$1"
  rm -f "${COOKIE_JAR}" "${LOGIN_BODY}"
  touch "${COOKIE_JAR}" "${LOGIN_BODY}"
  chmod 600 "${COOKIE_JAR}" "${LOGIN_BODY}"

  # Confirm unauthenticated /api/v1/aircat/status strictly returns 401
  unauth_code="$(curl -sS --cacert "${CA_CERT}" -o /dev/null -w '%{http_code}' "https://${HTTPS_HOST}:${HTTPS_PORT}/api/v1/aircat/status")"
  [ "${unauth_code}" = "401" ] || fail "expected 401 on unauthenticated /api/v1/aircat/status, got ${unauth_code}"

  if [ -z "${AUTH_PASS}" ]; then
    fail "MICHI_AUTH_PASSWORD not found in container env; cannot perform authenticated AirCat HTTPS check"
  fi

  # Build JSON login payload safely without echoing credentials to logs or process args
  esc_user="$(printf '%s' "${AUTH_USER}" | sed 's/\\/\\\\/g; s/"/\\"/g')"
  esc_pass="$(printf '%s' "${AUTH_PASS}" | sed 's/\\/\\\\/g; s/"/\\"/g')"
  printf '{"username":"%s","password":"%s"}' "${esc_user}" "${esc_pass}" > "${LOGIN_BODY}"

  login_code="$(curl -sS --cacert "${CA_CERT}" \
    -c "${COOKIE_JAR}" \
    -H "Content-Type: application/json" \
    --data-binary "@${LOGIN_BODY}" \
    -o /dev/null -w '%{http_code}' \
    "https://${HTTPS_HOST}:${HTTPS_PORT}/api/auth/login")"
  rm -f "${LOGIN_BODY}"
  [ "${login_code}" = "200" ] || fail "admin HTTPS login failed with HTTP ${login_code}"

  status_code="$(curl -sS --cacert "${CA_CERT}" \
    -b "${COOKIE_JAR}" \
    -o "${out_file}" -w '%{http_code}' \
    "https://${HTTPS_HOST}:${HTTPS_PORT}/api/v1/aircat/status")"
  [ "${status_code}" = "200" ] || { rm -f "${COOKIE_JAR}"; fail "authenticated HTTPS /api/v1/aircat/status failed with HTTP ${status_code}"; }

  # Verify authenticated HTTPS SSE channel responds 200 text/event-stream (bounded 2s probe)
  sse_hdr="${WORKDIR}/sse.headers"
  curl -sS --max-time 2 --cacert "${CA_CERT}" \
    -b "${COOKIE_JAR}" \
    -D "${sse_hdr}" -o /dev/null \
    "https://${HTTPS_HOST}:${HTTPS_PORT}/api/v1/events/sse" >/dev/null 2>&1 || true
  rm -f "${COOKIE_JAR}"
  grep -qi "^HTTP/.* 200" "${sse_hdr}" || fail "authenticated HTTPS /api/v1/events/sse did not return HTTP 200"
  grep -qi "text/event-stream" "${sse_hdr}" || fail "authenticated HTTPS /api/v1/events/sse missing text/event-stream"
  rm -f "${sse_hdr}"
}

printf '=== [7/18] Capturing pre-upgrade identity & authenticated AirCat SPKI ===\n'
PRE_INFO="${BACKUP_SESSION_DIR}/pre-server-info.json"
PRE_AIRCAT="${BACKUP_SESSION_DIR}/pre-aircat-status.json"
curl -fsS --cacert "${CA_CERT}" "https://${HTTPS_HOST}:${HTTPS_PORT}/api/v1/server/info" -o "${PRE_INFO}"
fetch_authenticated_aircat_status "${PRE_AIRCAT}"

PRE_MICHI_ID="$(json_str "${PRE_INFO}" "michi_id")"
PRE_PUBKEY="$(json_str "${PRE_INFO}" "public_key")"
PRE_HOME_ID="$(json_str "${PRE_INFO}" "michi_home_id")"
PRE_SERVER_ID="$(json_str "${PRE_INFO}" "server_id")"
PRE_SPKI="$(json_str "${PRE_AIRCAT}" "tls_spki_sha256")"
[ -n "${PRE_MICHI_ID}" ] || fail "pre-upgrade michi_id is empty"
[ -n "${PRE_SPKI}" ] || fail "pre-upgrade tls_spki_sha256 is empty"
printf 'OK: pre-upgrade michi_id=%s home_id=%s spki=%s\n' "${PRE_MICHI_ID}" "${PRE_HOME_ID}" "${PRE_SPKI}"

printf '=== [8/18] Stopping container cleanly (checkpoints SQLite WAL) ===\n'
docker stop -t 30 "${CONTAINER_NAME}" >/dev/null

printf '=== [9/18] Creating consistent protected backup of /config ===\n'
CONFIG_BACKUP_DIR="${BACKUP_SESSION_DIR}/config"
cp -a "${CONFIG_DIR}" "${CONFIG_BACKUP_DIR}"
chmod 700 "${CONFIG_BACKUP_DIR}"
printf 'OK: config backup stored at %s\n' "${CONFIG_BACKUP_DIR}"

printf '=== [10/18] Preserving stopped previous container as rollback ===\n'
ROLLBACK_CONTAINER_NAME="${CONTAINER_NAME}-rollback-${STAMP}"
docker rename "${CONTAINER_NAME}" "${ROLLBACK_CONTAINER_NAME}"
printf 'OK: previous container renamed to %s (stopped)\n' "${ROLLBACK_CONTAINER_NAME}"

printf '=== [11/18] Launching new %s container via docker run ===\n' "${MANIFEST_SERIES}"
if ! docker run -d \
  --name "${CONTAINER_NAME}" \
  --network host \
  --restart unless-stopped \
  --env-file "${ENV_BACKUP_FILE}" \
  -v "${CONFIG_DIR}:/config" \
  -v "${CACHE_DIR}:/cache" \
  -v "${MUSIC_DIR}:/music:ro" \
  "${TARGET_IMAGE_TAG}" >/dev/null; then
  printf 'ERROR: docker run failed; restoring previous rollback container...\n' >&2
  docker rm -f "${CONTAINER_NAME}" >/dev/null 2>&1 || true
  docker rename "${ROLLBACK_CONTAINER_NAME}" "${CONTAINER_NAME}"
  docker start "${CONTAINER_NAME}" >/dev/null
  fail "new container failed to start; previous container restored"
fi

printf '=== [12/18] Waiting for HTTP and verified HTTPS readiness ===\n'
READY_OK=0
ATTEMPT=0
while [ "${ATTEMPT}" -lt 30 ]; do
  ATTEMPT=$((ATTEMPT + 1))
  if curl -fsS "http://127.0.0.1:${HTTP_PORT}/health/ready" >/dev/null 2>&1 \
     && curl -fsS --cacert "${CA_CERT}" "https://${HTTPS_HOST}:${HTTPS_PORT}/health/ready" >/dev/null 2>&1; then
    READY_OK=1
    break
  fi
  sleep 1
done
[ "${READY_OK}" -eq 1 ] || fail "container did not become ready on HTTP:${HTTP_PORT} and HTTPS:${HTTPS_PORT} within 30s"
printf 'OK: HTTP:%s and verified HTTPS:%s /health/ready PASS\n' "${HTTP_PORT}" "${HTTPS_PORT}"

printf '=== [13-16/18] Verifying persistent identity, SPKI, exact commit, and discovery ===\n'
POST_INFO="${BACKUP_SESSION_DIR}/post-server-info.json"
POST_AIRCAT="${BACKUP_SESSION_DIR}/post-aircat-status.json"
POST_DISC="${BACKUP_SESSION_DIR}/post-discovery-status.json"

curl -fsS --cacert "${CA_CERT}" "https://${HTTPS_HOST}:${HTTPS_PORT}/api/v1/server/info" -o "${POST_INFO}"
curl -fsS --cacert "${CA_CERT}" "https://${HTTPS_HOST}:${HTTPS_PORT}/api/v1/discovery/status" -o "${POST_DISC}"
fetch_authenticated_aircat_status "${POST_AIRCAT}"

POST_MICHI_ID="$(json_str "${POST_INFO}" "michi_id")"
POST_PUBKEY="$(json_str "${POST_INFO}" "public_key")"
POST_HOME_ID="$(json_str "${POST_INFO}" "michi_home_id")"
POST_SERVER_ID="$(json_str "${POST_INFO}" "server_id")"
POST_COMMIT="$(json_str "${POST_INFO}" "commit")"
POST_TLS_READY="$(json_bool "${POST_INFO}" "tls_ready")"
POST_SPKI="$(json_str "${POST_AIRCAT}" "tls_spki_sha256")"
POST_AIRCAT_READY="$(json_bool "${POST_AIRCAT}" "tls_listener_ready")"
POST_DISC_READY="$(json_bool "${POST_DISC}" "ready")"

[ "${POST_MICHI_ID}" = "${PRE_MICHI_ID}" ] || fail "michi_id changed (${PRE_MICHI_ID} -> ${POST_MICHI_ID})"
[ "${POST_PUBKEY}" = "${PRE_PUBKEY}" ] || fail "public_key changed"
[ "${POST_HOME_ID}" = "${PRE_HOME_ID}" ] || fail "michi_home_id changed (${PRE_HOME_ID} -> ${POST_HOME_ID})"
[ "${POST_SERVER_ID}" = "${PRE_SERVER_ID}" ] || fail "server_id changed"
[ "${POST_SPKI}" = "${PRE_SPKI}" ] || fail "tls_spki_sha256 changed (${PRE_SPKI} -> ${POST_SPKI})"
[ "${POST_COMMIT}" = "${EXPECTED_COMMIT}" ] || fail "commit mismatch: got=${POST_COMMIT} expected=${EXPECTED_COMMIT}"
[ "${POST_TLS_READY}" = "true" ] || fail "server/info tls_ready != true"
[ "${POST_AIRCAT_READY}" = "true" ] || fail "aircat/status tls_listener_ready != true"
[ "${POST_DISC_READY}" = "true" ] || fail "discovery/status ready != true"

printf '=== [17-18/18] Upgrade verified cleanly ===\n'
printf '  container          : %s\n' "${CONTAINER_NAME}"
printf '  active_image       : %s\n' "${TARGET_IMAGE_TAG}"
printf '  commit             : %s\n' "${POST_COMMIT}"
printf '  michi_id           : %s (PERSISTENT)\n' "${POST_MICHI_ID}"
printf '  michi_home_id      : %s (PERSISTENT)\n' "${POST_HOME_ID}"
printf '  tls_spki_sha256    : %s (PERSISTENT)\n' "${POST_SPKI}"
printf '  aircat_unauth_401  : VERIFIED\n'
printf '  aircat_https_auth  : VERIFIED (CA=%s)\n' "${CA_CERT}"
printf '  rollback_container : %s\n' "${ROLLBACK_CONTAINER_NAME}"
printf '  rollback_image     : %s\n' "${ROLLBACK_IMAGE_TAG}"
printf '  backup_dir         : %s\n' "${BACKUP_SESSION_DIR}"
printf '\nExplicit rollback commands:\n'
printf '  Case A (container only): sh scripts/zimaos_rollback_r1731_docker_run.sh --mode container-only --container %s --rollback-container %s --ca-cert %s --http-port %s --https-port %s --https-host %s\n' \
  "${CONTAINER_NAME}" "${ROLLBACK_CONTAINER_NAME}" "${CA_CERT}" "${HTTP_PORT}" "${HTTPS_PORT}" "${HTTPS_HOST}"
printf '  Case B (full + config) : sh scripts/zimaos_rollback_r1731_docker_run.sh --mode full-with-config --container %s --rollback-container %s --config-dir %s --config-backup %s --ca-cert %s --http-port %s --https-port %s --https-host %s\n' \
  "${CONTAINER_NAME}" "${ROLLBACK_CONTAINER_NAME}" "${CONFIG_DIR}" "${CONFIG_BACKUP_DIR}" "${CA_CERT}" "${HTTP_PORT}" "${HTTPS_PORT}" "${HTTPS_HOST}"
