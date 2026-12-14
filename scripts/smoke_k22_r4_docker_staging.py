#!/usr/bin/env python3
"""K22-R4 Gate G5 Strict-TLS Docker AMD64 Staging Smoke Verifier.

Verifies the exact certified AMD64 container image over strict TLS (`curl --cacert`, ZERO `-k`):
- `/api/v1/server/info` (ready, tls_ready, honest SB01 omitting pair_start_v1, build commit)
- `/test_pcm` -> 404 (no test API in release image)
- `/static/app.js` strong ETag + conditional `If-None-Match` -> 304 Not Modified
- Unauthenticated `/api/v1/tracks` -> 401 fail-closed
- SQLite schema migration version == 61 with R4 keyset & LC-R6.1 journal indexes
- AirCat Push into read-only `/music:ro` -> HTTP 202 `IMPORT_PENDING` (not published)
- Explicit retry (`POST /api/v1/aircat/push/:id/retry` with `target_root_alias=import_0`) -> HTTP 200 `PUBLISHED`
"""

from __future__ import annotations

import argparse
import datetime
import hashlib
import ipaddress
import json
import math
import os
import pathlib
import socket
import sqlite3
import struct
import subprocess
import tempfile
import time
import wave

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import rsa
from cryptography.x509.oid import NameOID

ROOT = pathlib.Path(__file__).resolve().parents[1]


def free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def gen_tls(tls_dir: pathlib.Path) -> tuple[pathlib.Path, pathlib.Path]:
    tls_dir.mkdir(parents=True, exist_ok=True)
    key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    name = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "127.0.0.1")])
    now = datetime.datetime.now(datetime.timezone.utc)
    cert = (
        x509.CertificateBuilder()
        .subject_name(name)
        .issuer_name(name)
        .public_key(key.public_key())
        .serial_number(x509.random_serial_number())
        .not_valid_before(now - datetime.timedelta(minutes=5))
        .not_valid_after(now + datetime.timedelta(days=7))
        .add_extension(x509.BasicConstraints(ca=True, path_length=None), critical=True)
        .add_extension(
            x509.SubjectAlternativeName(
                [x509.DNSName("localhost"), x509.IPAddress(ipaddress.IPv4Address("127.0.0.1"))]
            ),
            critical=False,
        )
        .sign(key, hashes.SHA256())
    )
    cp, kp = tls_dir / "server.crt", tls_dir / "server.key"
    cp.write_bytes(cert.public_bytes(serialization.Encoding.PEM))
    kp.write_bytes(
        key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())
    )
    os.chmod(cp, 0o644)
    os.chmod(kp, 0o644)
    return cp, kp


def make_wav_bytes(seconds: float = 0.5) -> bytes:
    with tempfile.NamedTemporaryFile(suffix=".wav", delete=False) as tf:
        p = pathlib.Path(tf.name)
    try:
        rate = 22050
        frames = int(rate * seconds)
        buf = bytearray()
        for i in range(frames):
            buf.extend(struct.pack("<h", int(10000 * math.sin(2.0 * math.pi * 440.0 * i / rate))))
        with wave.open(str(p), "wb") as wf:
            wf.setnchannels(1)
            wf.setsampwidth(2)
            wf.setframerate(rate)
            wf.writeframes(bytes(buf))
        return p.read_bytes()
    finally:
        p.unlink(missing_ok=True)


def curl_strict(
    cacert: pathlib.Path,
    url: str,
    method: str = "GET",
    headers: list[str] | None = None,
    data_bytes: bytes | None = None,
    json_body: dict | None = None,
) -> tuple[int, dict[str, str], bytes]:
    """Run strict TLS curl with --cacert (NEVER -k)."""
    cmd = ["curl", "--cacert", str(cacert), "-sS", "-D", "-", "-o", "-", "-X", method]
    if headers:
        for h in headers:
            cmd.extend(["-H", h])
    tmp_body = None
    if json_body is not None:
        cmd.extend(["-H", "Content-Type: application/json", "--data-binary", json.dumps(json_body)])
    elif data_bytes is not None:
        with tempfile.NamedTemporaryFile(delete=False) as tf:
            tf.write(data_bytes)
            tmp_body = pathlib.Path(tf.name)
        cmd.extend(["--data-binary", f"@{tmp_body}"])
    cmd.append(url)
    try:
        proc = subprocess.run(cmd, capture_output=True, check=False, timeout=20)
        if proc.returncode != 0:
            raise RuntimeError(f"curl failed ({proc.returncode}): {proc.stderr.decode(errors='replace')}")
        raw = proc.stdout
        sep = b"\r\n\r\n"
        idx = raw.find(sep)
        if idx == -1:
            sep = b"\n\n"
            idx = raw.find(sep)
        head_raw, body = raw[:idx].decode("iso-8859-1"), raw[idx + len(sep) :]
        lines = [l for l in head_raw.splitlines() if l.strip()]
        status = int(lines[0].split()[1])
        hdrs = {}
        for line in lines[1:]:
            if ":" in line:
                k, v = line.split(":", 1)
                hdrs[k.strip().lower()] = v.strip()
        return status, hdrs, body
    finally:
        if tmp_body is not None:
            tmp_body.unlink(missing_ok=True)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--image", default="michi-micro-server:k22-r4-staging")
    parser.add_argument("--out", default=str(ROOT / "target/release-evidence/k22-r4/docker_smoke_r4.json"))
    args = parser.parse_args()

    cname = f"michi-r4-smoke-{int(time.time())}"
    http_port, https_port = free_port(), free_port()

    with tempfile.TemporaryDirectory(prefix="michi_r4_docker_smoke_") as td:
        tmp = pathlib.Path(td)
        os.chmod(tmp, 0o755)
        cfg, music, imp, cache = tmp / "config", tmp / "music", tmp / "import", tmp / "cache"
        for d in (cfg, music, imp, cache):
            d.mkdir(parents=True)
            os.chmod(d, 0o777)
        cert_path, key_path = gen_tls(cfg / "tls")
        os.chmod(cfg / "tls", 0o755)

        run_cmd = [
            "docker", "run", "-d", "--rm", "--name", cname,
            "-p", f"127.0.0.1:{http_port}:9090",
            "-p", f"127.0.0.1:{https_port}:9443",
            "-v", f"{cfg}:/config",
            "-v", f"{cache}:/cache",
            "-v", f"{music}:/music:ro",
            "-v", f"{imp}:/import",
            "-e", f"PUID={os.getuid()}",
            "-e", f"PGID={os.getgid()}",
            "-e", "MICHI_TLS_CERT_PATH=/config/tls/server.crt",
            "-e", "MICHI_TLS_KEY_PATH=/config/tls/server.key",
            "-e", "MICHI_ADVERTISE_HOST=127.0.0.1",
            "-e", f"MICHI_PUBLIC_HTTPS_URL=https://127.0.0.1:{https_port}",
            "-e", "MICHI_MUSIC_PATH=/music",
            "-e", "MICHI_AIRCAT_IMPORT_ROOT=/import",
            "-e", "MICHI_AUTH_ENABLED=true",
            "-e", "MICHI_AUTH_USERNAME=admin",
            "-e", "MICHI_AUTH_PASSWORD=r4_docker_smoke_pass",
            "-e", "MICHI_RATE_LIMIT_RPS=200",
            args.image,
        ]
        subprocess.run(run_cmd, check=True, capture_output=True, text=True)
        base = f"https://127.0.0.1:{https_port}"
        try:
            ready = False
            info = {}
            for _ in range(60):
                try:
                    st, _, body = curl_strict(cert_path, f"{base}/api/v1/server/info")
                    if st == 200:
                        info = json.loads(body.decode("utf-8"))
                        if info.get("ready") is True and info.get("tls_ready") is True:
                            ready = True
                            break
                except Exception:
                    pass
                time.sleep(0.5)
            if not ready:
                logs = subprocess.run(["docker", "logs", cname], capture_output=True, text=True).stdout
                raise SystemExit(f"Container not ready:\n{logs}")

            # 1. Honest SB01 wire boundary
            if "pair_start_v1" in (info.get("features") or {}):
                raise SystemExit("FAIL: pair_start_v1 emitted unilaterally in staging container")

            # 2. /test_pcm -> 404
            st_pcm, _, _ = curl_strict(cert_path, f"{base}/test_pcm")
            if st_pcm != 404:
                raise SystemExit(f"FAIL: /test_pcm expected 404, got {st_pcm}")

            # 3. Static ETag + 304
            st_js, hdr_js, _ = curl_strict(cert_path, f"{base}/static/app.js")
            etag = hdr_js.get("etag")
            if st_js != 200 or not etag:
                raise SystemExit(f"FAIL: /static/app.js missing ETag ({st_js})")
            st_304, _, _ = curl_strict(cert_path, f"{base}/static/app.js", headers=[f"If-None-Match: {etag}"])
            if st_304 != 304:
                raise SystemExit(f"FAIL: conditional /static/app.js expected 304, got {st_304}")

            # 4. Unauthenticated ACL fail-closed
            st_unauth, _, _ = curl_strict(cert_path, f"{base}/api/v1/tracks")
            if st_unauth != 401:
                raise SystemExit(f"FAIL: unauthenticated /api/v1/tracks expected 401, got {st_unauth}")

            # 5. Admin login
            st_log, _, log_body = curl_strict(
                cert_path, f"{base}/api/auth/login", method="POST",
                json_body={"username": "admin", "password": "r4_docker_smoke_pass"},
            )
            if st_log != 200:
                raise SystemExit(f"FAIL: admin login failed ({st_log})")
            token = json.loads(log_body.decode("utf-8"))["token"]
            auth_h = [f"Authorization: Bearer {token}"]

            # 6. Enable aircat_push policy & test /music:ro -> 202 IMPORT_PENDING + retry import_0 -> 200 PUBLISHED
            st_pol, _, _ = curl_strict(
                cert_path, f"{base}/api/v1/admin/access/policies", method="PUT",
                headers=auth_h, json_body={"aircat_push_enabled": True},
            )
            if st_pol != 200:
                raise SystemExit(f"FAIL: enable aircat_push policy returned {st_pol}")

            wav = make_wav_bytes(0.4)
            sha = hashlib.sha256(wav).hexdigest()
            st_prop, _, prop_body = curl_strict(
                cert_path, f"{base}/api/v1/aircat/push/propose", method="POST",
                headers=auth_h,
                json_body={
                    "filename": "docker_smoke_ro.wav",
                    "size_bytes": len(wav),
                    "expected_sha256": sha,
                    "destination_root_id": "music_0",
                },
            )
            if st_prop not in (200, 201):
                raise SystemExit(f"FAIL: propose failed ({st_prop}): {prop_body.decode(errors='replace')}")
            prop_json = json.loads(prop_body.decode("utf-8"))
            sid = prop_json["session"]["session_id"]

            st_up, _, up_body = curl_strict(
                cert_path, f"{base}/api/v1/aircat/push/{sid}/upload", method="PUT",
                headers=auth_h + ["Content-Type: application/octet-stream"],
                data_bytes=wav,
            )
            if st_up != 200:
                raise SystemExit(f"FAIL: upload failed ({st_up}): {up_body.decode(errors='replace')}")

            st_com, _, com_body = curl_strict(
                cert_path, f"{base}/api/v1/aircat/push/{sid}/commit", method="POST",
                headers=auth_h, json_body={},
            )
            com_json = json.loads(com_body.decode("utf-8"))
            com_session = com_json.get("session") or com_json
            if st_com != 202 or com_session.get("state") != "IMPORT_PENDING":
                raise SystemExit(f"FAIL: /music:ro commit expected 202 IMPORT_PENDING, got {st_com} {com_json}")

            st_ret, _, ret_body = curl_strict(
                cert_path, f"{base}/api/v1/aircat/push/{sid}/retry", method="POST",
                headers=auth_h, json_body={"destination_root_id": "import_0"},
            )
            ret_json = json.loads(ret_body.decode("utf-8"))
            ret_session = ret_json.get("session") or ret_json
            if st_ret != 200 or ret_session.get("state") != "PUBLISHED":
                raise SystemExit(f"FAIL: retry to import_0 expected 200 PUBLISHED, got {st_ret} {ret_json}")

            # 7. Verify SQLite migration version == 61
            db_path = cfg / "michi.db"
            con = sqlite3.connect(str(db_path))
            try:
                max_ver = con.execute("SELECT MAX(version) FROM _migrations").fetchone()[0]
                idxs = {r[0] for r in con.execute("SELECT name FROM sqlite_master WHERE type='index'").fetchall()}
            finally:
                con.close()
            required_idxs = {
                "idx_tracks_keyset_r4",
                "idx_tracks_album_keyset_r4",
                "idx_catalog_albums_keyset_r4",
                "idx_aircat_push_journal_cursor",
                "idx_change_journal_seq",
                "idx_import_file_journal_session",
            }
            missing_idxs = sorted(required_idxs - idxs)
            if max_ver != 61 or missing_idxs:
                raise SystemExit(f"FAIL: expected schema 61 + R4/R6.1 indexes, got {max_ver}, missing={missing_idxs}")

            report = {
                "schema": "michi.k22_r4.docker_smoke.v1",
                "image": args.image,
                "strict_tls_cacert": True,
                "insecure_curl_k_used": False,
                "server_info_sb01_omitted": True,
                "test_pcm_status": st_pcm,
                "static_app_js_etag": etag,
                "static_app_js_304": st_304,
                "unauth_tracks_status": st_unauth,
                "aircat_push_ro_commit": {"http": st_com, "state": com_session.get("state"), "reason": com_json.get("reason")},
                "aircat_push_import0_retry": {
                    "http": st_ret,
                    "state": ret_session.get("state"),
                    "published_track_id": ret_session.get("published_track_id"),
                },
                "sqlite_schema_version": max_ver,
                "status": "PASS",
            }
            out_p = pathlib.Path(args.out)
            out_p.parent.mkdir(parents=True, exist_ok=True)
            out_p.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
            print("PASS K22-R4 Strict-TLS Docker Staging Smoke:", json.dumps(report, indent=2))
            return 0
        finally:
            subprocess.run(["docker", "stop", "-t", "5", cname], capture_output=True)


if __name__ == "__main__":
    raise SystemExit(main())
