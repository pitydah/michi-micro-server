#!/bin/sh
# Michi Micro Server R1.7.3.1 — Explicit ZimaOS `docker run` Rollback Script (S731-10)
#
# POSIX sh compatible. Zero Docker Compose. Zero OpenSSL. Zero `curl -k`.
# Supports:
#   --mode container-only   : Stops & archives the R1.7.3.1 container and restarts the preserved
#                             R1.7.2 rollback container with current /config (valid when DB schema
#                             remained compatible, e.g. schema v55 -> v55).
#   --mode full-with-config : Stops & archives the R1.7.3.1 container, archives current /config to
#                             <config-dir>.failed-r1731-<stamp>, restores the consistent pre-upgrade
#                             /config backup, and restarts the preserved R1.7.2 rollback container.
#
# Never touches /music, /cache, or unrelated production containers.

set -eu

MODE="container-only"
CONTAINER_NAME="michi-micro-server-r172-lab"
ROLLBACK_CONTAINER_NAME=""
CONFIG_DIR="/DATA/AppData/michi-r172-lab/config"
CONFIG_BACKUP=""
CA_CERT="/DATA/AppData/michi-r172-artifacts/ca.crt"
HTTP_PORT="19090"
HTTPS_PORT="19443"
HTTPS_HOST="192.168.31.69"

while [ "$#" -gt 0 ]; do
  case "$1" in
    --mode) MODE="$2"; shift 2 ;;
    --container) CONTAINER_NAME="$2"; shift 2 ;;
    --rollback-container) ROLLBACK_CONTAINER_NAME="$2"; shift 2 ;;
    --config-dir) CONFIG_DIR="$2"; shift 2 ;;
    --config-backup) CONFIG_BACKUP="$2"; shift 2 ;;
    --ca-cert) CA_CERT="$2"; shift 2 ;;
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

[ -n "${ROLLBACK_CONTAINER_NAME}" ] || fail "--rollback-container is required"
[ -f "${CA_CERT}" ] || fail "CA certificate not found at ${CA_CERT}"
docker inspect "${ROLLBACK_CONTAINER_NAME}" >/dev/null 2>&1 || fail "rollback container '${ROLLBACK_CONTAINER_NAME}' not found"

case "${MODE}" in
  container-only|full-with-config) ;;
  *) fail "invalid --mode '${MODE}' (expected container-only or full-with-config)" ;;
esac

if [ "${MODE}" = "full-with-config" ]; then
  [ -n "${CONFIG_BACKUP}" ] && [ -d "${CONFIG_BACKUP}" ] || fail "--config-backup directory is required for full-with-config mode"
fi

STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
FAILED_CONTAINER_NAME="${CONTAINER_NAME}-failed-r1731-${STAMP}"

printf '=== [1/5] Stopping current container %s ===\n' "${CONTAINER_NAME}"
if docker inspect "${CONTAINER_NAME}" >/dev/null 2>&1; then
  docker stop -t 30 "${CONTAINER_NAME}" >/dev/null 2>&1 || true
  docker rename "${CONTAINER_NAME}" "${FAILED_CONTAINER_NAME}"
  printf 'OK: failed container archived (stopped) as %s\n' "${FAILED_CONTAINER_NAME}"
fi

if [ "${MODE}" = "full-with-config" ]; then
  printf '=== [2/5] Restoring consistent pre-upgrade /config backup ===\n'
  printf 'SECURITY NOTICE: --mode full-with-config restores the pre-upgrade SQLite snapshot.\n' >&2
  printf '  Any Home revocations, role changes, or serial bumps issued AFTER the backup will be reverted.\n' >&2
  printf '  Prefer --mode container-only whenever SQLite is intact; re-verify Home revocations after full restore.\n' >&2
  FAILED_CONFIG_ARCHIVE="${CONFIG_DIR}.failed-r1731-${STAMP}"
  mv "${CONFIG_DIR}" "${FAILED_CONFIG_ARCHIVE}"
  cp -a "${CONFIG_BACKUP}" "${CONFIG_DIR}"
  printf 'OK: previous /config archived to %s and backup restored from %s\n' "${FAILED_CONFIG_ARCHIVE}" "${CONFIG_BACKUP}"
else
  printf '=== [2/5] Mode container-only: keeping existing /config intact (preserves Home revocations & serials) ===\n'
fi

printf '=== [3/5] Restoring and starting rollback container %s -> %s ===\n' "${ROLLBACK_CONTAINER_NAME}" "${CONTAINER_NAME}"
docker rename "${ROLLBACK_CONTAINER_NAME}" "${CONTAINER_NAME}"
docker start "${CONTAINER_NAME}" >/dev/null

printf '=== [4/5] Verifying HTTP and verified HTTPS readiness after rollback ===\n'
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
[ "${READY_OK}" -eq 1 ] || fail "rollback container failed readiness check"

printf '=== [5/5] Rollback complete ===\n'
RESTORED_IMAGE="$(docker inspect --format '{{.Config.Image}}' "${CONTAINER_NAME}")"
printf '  mode              : %s\n' "${MODE}"
printf '  active_container  : %s\n' "${CONTAINER_NAME}"
printf '  restored_image    : %s\n' "${RESTORED_IMAGE}"
printf '  archived_failed   : %s\n' "${FAILED_CONTAINER_NAME}"
printf '  health_ready      : HTTP:%s + HTTPS:%s PASS\n' "${HTTP_PORT}" "${HTTPS_PORT}"
