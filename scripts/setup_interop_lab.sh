#!/usr/bin/env bash
# KILLCRITIC R1.7 — Reproducible Isolated Interop Lab Provisioner (R17-12)
#
# Creates strictly isolated lab volumes under deploy/lab/lab-data/ with:
#   - 3 deterministic synthetic WAV audio fixtures (ZERO private user music)
#   - Self-contained Lab CA + CA-chained leaf certificate (SAN = LAN IP + 127.0.0.1 + localhost)
#   - Exact RFC 7469 / OkHttp SPKI SHA-256 pin (sha256/<44-char-base64>)
#   - Isolated lab .env file for docker-compose.lab.yml
#
# Usage:
#   bash scripts/setup_interop_lab.sh [--lan-ip 192.168.x.y] [--port 19090] [--tls-port 19443]

set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
LAB_DIR="${ROOT_DIR}/deploy/lab/lab-data"
LAN_IP=""
HTTP_PORT=19090
TLS_PORT=19443

while [[ $# -gt 0 ]]; do
  case "$1" in
    --lan-ip) LAN_IP="$2"; shift 2 ;;
    --port) HTTP_PORT="$2"; shift 2 ;;
    --tls-port) TLS_PORT="$2"; shift 2 ;;
    *) echo "Unknown argument: $1" >&2; exit 1 ;;
  esac
done

if [[ -z "$LAN_IP" ]]; then
  LAN_IP="$(ip -4 route get 1.1.1.1 2>/dev/null | awk '{for(i=1;i<=NF;i++) if($i=="src") print $(i+1); exit}' || true)"
  if [[ -z "$LAN_IP" ]]; then
    LAN_IP="127.0.0.1"
  fi
fi

mkdir -p "${LAB_DIR}/config/tls" "${LAB_DIR}/cache" "${LAB_DIR}/music"

echo "=== Generating deterministic synthetic WAV fixtures (no private user music) ==="
python3 - "${LAB_DIR}/music" <<'PY'
import hashlib, json, math, os, struct, sys, wave

music_dir = sys.argv[1]
fixtures = [
    ("01_lab_sine_440hz.wav", 440.0, 2.0),
    ("02_lab_sine_523hz.wav", 523.25, 2.0),
    ("03_lab_sine_659hz.wav", 659.25, 2.0),
]
manifest = []
sr = 48000
for name, freq, secs in fixtures:
    path = os.path.join(music_dir, name)
    nframes = int(sr * secs)
    with wave.open(path, "wb") as wf:
        wf.setnchannels(2)
        wf.setsampwidth(2)
        wf.setframerate(sr)
        frames = bytearray()
        for i in range(nframes):
            val = int(12000.0 * math.sin(2.0 * math.pi * freq * i / sr))
            frames.extend(struct.pack("<hh", val, val))
        wf.writeframes(frames)
    with open(path, "rb") as f:
        raw = f.read()
    manifest.append({
        "filename": name,
        "size_bytes": len(raw),
        "sha256": hashlib.sha256(raw).hexdigest(),
    })

with open(os.path.join(music_dir, "fixtures-manifest.json"), "w", encoding="utf-8") as f:
    json.dump({"fixtures": manifest}, f, indent=2)
print(f"Generated {len(manifest)} synthetic WAV fixtures in {music_dir}")
PY

echo "=== Generating Lab Private CA + CA-chained TLS leaf cert (SAN: localhost, 127.0.0.1, ${LAN_IP}) ==="
TLS_DIR="${LAB_DIR}/config/tls"
cat > "${TLS_DIR}/ca.cnf" <<'EOF'
[req]
distinguished_name = dn
x509_extensions = v3_ca
prompt = no
[dn]
CN = Michi R1.7 Interop Lab Root CA
O = Michi Lab Only (Do Not Trust In Production)
[v3_ca]
basicConstraints = critical, CA:TRUE, pathlen:0
keyUsage = critical, keyCertSign, cRLSign
subjectKeyIdentifier = hash
EOF

cat > "${TLS_DIR}/leaf.cnf" <<EOF
[req]
distinguished_name = dn
req_extensions = v3_req
prompt = no
[dn]
CN = ${LAN_IP}
O = Michi R1.7 Interop Lab Server
[v3_req]
basicConstraints = critical, CA:FALSE
keyUsage = critical, digitalSignature, keyEncipherment
extendedKeyUsage = serverAuth
subjectAltName = DNS:localhost,IP:127.0.0.1,IP:${LAN_IP}
EOF

openssl ecparam -name prime256v1 -genkey -noout -out "${TLS_DIR}/ca.key"
openssl req -x509 -new -key "${TLS_DIR}/ca.key" -sha256 -days 30 \
  -config "${TLS_DIR}/ca.cnf" -out "${TLS_DIR}/ca.crt"

openssl ecparam -name prime256v1 -genkey -noout -out "${TLS_DIR}/server.key"
openssl req -new -key "${TLS_DIR}/server.key" -config "${TLS_DIR}/leaf.cnf" -out "${TLS_DIR}/server.csr"
openssl x509 -req -in "${TLS_DIR}/server.csr" -CA "${TLS_DIR}/ca.crt" -CAkey "${TLS_DIR}/ca.key" \
  -CAcreateserial -out "${TLS_DIR}/server.crt" -days 30 -sha256 \
  -extfile "${TLS_DIR}/leaf.cnf" -extensions v3_req

cat "${TLS_DIR}/server.crt" "${TLS_DIR}/ca.crt" > "${TLS_DIR}/fullchain.pem"
chmod 600 "${TLS_DIR}/server.key" "${TLS_DIR}/ca.key"

SPKI_B64="$(openssl x509 -in "${TLS_DIR}/server.crt" -pubkey -noout | openssl pkey -pubin -outform DER | openssl dgst -sha256 -binary | base64)"
SPKI_HEX="$(openssl x509 -in "${TLS_DIR}/server.crt" -pubkey -noout | openssl pkey -pubin -outform DER | openssl dgst -sha256 -hex | awk '{print $NF}')"

cat > "${LAB_DIR}/lab.env" <<EOF
MICHI_LAB_PORT=${HTTP_PORT}
MICHI_LAB_TLS_PORT=${TLS_PORT}
MICHI_LAB_ADMIN_USER=labadmin
MICHI_LAB_ADMIN_PASS=MichiLabR17CertPass!
MICHI_LAB_TLS_CERT_PATH=/config/tls/fullchain.pem
MICHI_LAB_TLS_KEY_PATH=/config/tls/server.key
MICHI_LAB_PUBLIC_HTTPS_URL=https://${LAN_IP}:${TLS_PORT}
EOF

cat > "${LAB_DIR}/lab-trust-summary.json" <<EOF
{
  "lan_ip": "${LAN_IP}",
  "http_base_url": "http://${LAN_IP}:${HTTP_PORT}",
  "https_pinned_base_url": "https://${LAN_IP}:${TLS_PORT}",
  "okhttp_spki_pin": "sha256/${SPKI_B64}",
  "spki_sha256_hex": "${SPKI_HEX}",
  "lab_ca_cert_path": "${TLS_DIR}/ca.crt",
  "note": "Temporary lab credentials and CA only. Never use in production."
}
EOF

echo ""
echo "✅ Isolated R1.7 Interop Lab provisioned at: ${LAB_DIR}"
echo "   HTTP Discovery URL : http://${LAN_IP}:${HTTP_PORT}"
echo "   HTTPS Pinned URL   : https://${LAN_IP}:${TLS_PORT}"
echo "   OkHttp SPKI Pin    : sha256/${SPKI_B64}"
echo "   Lab Root CA (for Android Network Security Config): ${TLS_DIR}/ca.crt"
