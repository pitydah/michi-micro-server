#!/bin/sh
# KILLCRITIC R1.7.2 — Non-Destructive Read-Only ZimaOS / Docker Host Preflight (R172-12)
#
# Performs ZERO modifications to the host, containers, volumes, or firewall.
# Checks: architecture, Docker, Docker Compose, disk space, shared host-networking ports
# (HTTP, HTTPS, Whisker UDP 53318, mDNS UDP 5353, Snapcast 1704/1705, MQTT 1883),
# existing Michi containers/compose paths, lab volumes, permissions, imported image & checksum.
#
# Usage (POSIX sh / ZimaOS compatible):
#   sh scripts/zimaos_preflight_r172.sh [--image michi-micro-server:r1.7.2-<sha>] [--tar /path/to.tar] [--lab-dir /DATA/AppData/michi-r172-lab]

set -eu

IMAGE_TAG=""
TAR_FILE=""
LAB_DIR="/DATA/AppData/michi-r172-lab"
LAB_HTTP_PORT="19090"
LAB_TLS_PORT="19443"

while [ "$#" -gt 0 ]; do
  case "$1" in
    --image) IMAGE_TAG="$2"; shift 2 ;;
    --tar) TAR_FILE="$2"; shift 2 ;;
    --lab-dir) LAB_DIR="$2"; shift 2 ;;
    --port) LAB_HTTP_PORT="$2"; shift 2 ;;
    --tls-port) LAB_TLS_PORT="$2"; shift 2 ;;
    *) echo "Unknown arg: $1" >&2; exit 1 ;;
  esac
done

echo "=== Michi Micro Server R1.7.2 — Read-Only Host Preflight ==="
echo "1. Host architecture : $(uname -m) ($(uname -s) $(uname -r))"

if command -v docker >/dev/null 2>&1; then
  echo "2. Docker version    : $(docker --version)"
  echo "   Docker arch       : $(docker info --format '{{.Architecture}}' 2>/dev/null || echo unknown)"
else
  echo "FAIL: docker not found" >&2
  exit 1
fi

if docker compose version >/dev/null 2>&1; then
  echo "3. Compose version   : $(docker compose version)"
else
  echo "WARN: docker compose plugin not detected"
fi

echo "4. Disk free (/DATA or /):"
if [ -d "/DATA" ]; then
  df -h /DATA | tail -n 1
else
  df -h / | tail -n 1
fi

echo "5. Existing Michi containers (read-only inspection):"
docker ps -a --filter "name=michi" --format "   {{.Names}} | image={{.Image}} | status={{.Status}}" || true
for cname in $(docker ps --filter "name=michi" --format "{{.Names}}" 2>/dev/null || true); do
  cfile="$(docker inspect "$cname" --format '{{index .Config.Labels "com.docker.compose.project.config_files"}}' 2>/dev/null || true)"
  echo "   -> active container '$cname' compose: ${cfile:-<unknown>}"
done

echo "6. Shared host-networking port audit (network_mode: host):"
if command -v ss >/dev/null 2>&1; then
  for p in "${LAB_HTTP_PORT}" "${LAB_TLS_PORT}" 9090 9443 1704 1705 1883; do
    if ss -ltnH "sport = :${p}" 2>/dev/null | grep -q .; then
      echo "   TCP :${p} -> IN USE"
    else
      echo "   TCP :${p} -> free"
    fi
  done
  for u in 53318 5353; do
    if ss -lunH "sport = :${u}" 2>/dev/null | grep -q .; then
      echo "   UDP :${u} -> ACTIVE LISTENER (shared multicast/mDNS namespace)"
    else
      echo "   UDP :${u} -> free"
    fi
  done
else
  echo "   INFO: 'ss' not installed; skipping socket check"
fi

echo "7. Lab directory check (${LAB_DIR}):"
if [ -d "${LAB_DIR}" ]; then
  ls -ld "${LAB_DIR}" "${LAB_DIR}/config" "${LAB_DIR}/cache" "${LAB_DIR}/music" 2>/dev/null || true
  if [ -f "${LAB_DIR}/.env" ]; then
    echo "   .env permissions: $(stat -c '%a' "${LAB_DIR}/.env" 2>/dev/null || ls -l "${LAB_DIR}/.env")"
  fi
else
  echo "   INFO: ${LAB_DIR} does not exist yet (will be created by operator before up -d)"
fi

if [ -n "${TAR_FILE}" ]; then
  echo "8. Tarball checksum check (${TAR_FILE}):"
  if [ -f "${TAR_FILE}" ]; then
    sha256sum "${TAR_FILE}"
    if [ -f "${TAR_FILE}.sha256" ]; then
      (cd "$(dirname "${TAR_FILE}")" && sha256sum -c "$(basename "${TAR_FILE}.sha256")")
    fi
  else
    echo "   FAIL: tarball not found at ${TAR_FILE}" >&2
    exit 1
  fi
fi

if [ -n "${IMAGE_TAG}" ]; then
  echo "9. Local Docker image check (${IMAGE_TAG}):"
  if docker image inspect "${IMAGE_TAG}" >/dev/null 2>&1; then
    docker image inspect "${IMAGE_TAG}" --format '   id={{.Id}} arch={{.Architecture}} rev={{index .Config.Labels "org.opencontainers.image.revision"}} link={{index .Config.Labels "org.michi.link.contract_pin"}} canonical={{index .Config.Labels "org.michi.canonical"}}'
  else
    echo "   INFO: image '${IMAGE_TAG}' is not loaded yet (run 'docker load -i <tarball>')"
  fi
fi

echo "=== Preflight complete (read-only; zero changes made to host) ==="
