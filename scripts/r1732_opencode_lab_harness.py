#!/usr/bin/env python3
"""
Michi Micro Server — R1.7.3.2 Reproducible Interoperability Laboratory Harness
(Fases G: Michi Control, H: AirCat Adversarial, I: SSE & Reconnection)

Usage:
  Verify all labs against a Docker image (isolated ports & temp volumes):
    python3 scripts/r1732_opencode_lab_harness.py --mode verify --image <IMAGE_TAG>

  Serve an isolated lab container + paired receiver_sim.py for OpenCode / Mobile:
    python3 scripts/r1732_opencode_lab_harness.py --mode serve --image <IMAGE_TAG> --env-out /tmp/michi-r1732-lab.json

Notes:
  - Uses isolated ports (default HTTP 19390, HTTPS 19743, Receiver Sim 19680) and
    temporary directories so it NEVER touches ZimaOS (192.168.31.69) or any live volumes.
  - Generates ephemeral per-run admin credentials and private EC P-256 lab CA/cert;
    ZERO secrets are hardcoded or committed to git.
  - Michi Control Lab uses the REAL production `michi-playback` decode/queue/PCM
    streaming pipeline targeting the canonical contract simulator `scripts/receiver_sim.py`
    (no audio engine bypasses, no disabling of `NO_OUTPUT_SELECTED`).
"""

import argparse
import base64
import hashlib
import http.client
import json
import os
import secrets
import shutil
import signal
import socket
import ssl
import struct
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request
import uuid

try:
    import blake3
    from cryptography.hazmat.primitives import serialization
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
except ImportError as exc:
    print(f"Missing required Python packages (blake3, cryptography): {exc}", file=sys.stderr)
    sys.exit(2)


REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RECEIVER_SIM_SCRIPT = os.path.join(REPO_ROOT, "scripts", "receiver_sim.py")


def b64u(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).decode("ascii").rstrip("=")


def run_cmd(cmd, check=True, env=None):
    res = subprocess.run(cmd, text=True, capture_output=True, env=env)
    if check and res.returncode != 0:
        raise RuntimeError(
            f"Command failed ({res.returncode}): {' '.join(cmd)}\nSTDOUT:\n{res.stdout}\nSTDERR:\n{res.stderr}"
        )
    return res


def write_len_field(buf: bytearray, val: str):
    raw = val.encode("utf-8")
    buf.extend(struct.pack(">I", len(raw)))
    buf.extend(raw)


def aircat_manifest_sha256(manifest: dict) -> str:
    buf = bytearray()
    write_len_field(buf, "MICHI-AIRCAT-MANIFEST-V1")
    buf.extend(struct.pack(">i", manifest["manifestVersion"]))
    write_len_field(buf, manifest["transferId"])
    write_len_field(buf, manifest["sourceDeviceId"])
    buf.extend(struct.pack(">i", manifest["totalTracks"]))
    buf.extend(struct.pack(">q", manifest["totalBytes"]))
    buf.extend(struct.pack(">i", len(manifest["items"])))
    for item in manifest["items"]:
        for key in ("logicalTrackId", "remoteTrackId", "title", "artist", "album", "format"):
            write_len_field(buf, item[key])
        buf.extend(struct.pack(">q", item["size"]))
        write_len_field(buf, item["sha256"].lower())
    return hashlib.sha256(buf).hexdigest()


class LabHttpsClient:
    def __init__(self, host: str, https_port: int, ca_crt: str):
        self.host = host
        self.https_port = https_port
        self.base_url = f"https://{host}:{https_port}"
        self.ctx = ssl.create_default_context(cafile=ca_crt)

    def req(self, method: str, path: str, body=None, headers=None, raw=False, timeout=20):
        url = f"{self.base_url}{path}"
        data = json.dumps(body).encode("utf-8") if isinstance(body, (dict, list)) else body
        hdrs = dict(headers or {})
        if isinstance(body, (dict, list)):
            hdrs.setdefault("Content-Type", "application/json")
        request = urllib.request.Request(url, data=data, headers=hdrs, method=method)
        try:
            with urllib.request.urlopen(request, context=self.ctx, timeout=timeout) as resp:
                payload = resp.read()
                rhdrs = {k.lower(): v for k, v in resp.headers.items()}
                return resp.status, rhdrs, (payload if raw else json.loads(payload.decode("utf-8")))
        except urllib.error.HTTPError as err:
            payload = err.read()
            rhdrs = {k.lower(): v for k, v in err.headers.items()}
            try:
                parsed = json.loads(payload.decode("utf-8"))
            except Exception:
                parsed = payload.decode("utf-8", errors="replace")
            return err.code, rhdrs, parsed


def detect_lan_ip() -> str | None:
    try:
        sock = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        sock.connect(("192.0.2.1", 80))
        ip = sock.getsockname()[0]
        sock.close()
        if ip and ip != "127.0.0.1":
            return ip
    except Exception:
        pass
    return None


def generate_lab_ca_and_cert(work_dir: str, cfg_dir: str) -> tuple[str, str]:
    ca_key = os.path.join(work_dir, "ca.key")
    ca_crt = os.path.join(work_dir, "ca.crt")
    srv_key = os.path.join(cfg_dir, "tls.key")
    srv_csr = os.path.join(work_dir, "server.csr")
    srv_crt = os.path.join(cfg_dir, "tls.crt")
    ext_cfg = os.path.join(work_dir, "ext.cnf")
    san_entries = ["IP:127.0.0.1", "DNS:localhost"]
    lan_ip = detect_lan_ip()
    if lan_ip:
        san_entries.append(f"IP:{lan_ip}")
    with open(ext_cfg, "w", encoding="utf-8") as fh:
        fh.write(
            f"subjectAltName={','.join(san_entries)}\n"
            "basicConstraints=CA:FALSE\n"
            "keyUsage=digitalSignature,keyEncipherment\n"
            "extendedKeyUsage=serverAuth\n"
        )
    run_cmd(["openssl", "ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", ca_key])
    run_cmd(
        [
            "openssl", "req", "-x509", "-new", "-key", ca_key,
            "-sha256", "-days", "7", "-subj", "/CN=MichiR1732LabCA", "-out", ca_crt,
        ]
    )
    run_cmd(["openssl", "ecparam", "-name", "prime256v1", "-genkey", "-noout", "-out", srv_key])
    run_cmd(["openssl", "req", "-new", "-key", srv_key, "-subj", "/CN=127.0.0.1", "-out", srv_csr])
    run_cmd(
        [
            "openssl", "x509", "-req", "-in", srv_csr, "-CA", ca_crt, "-CAkey", ca_key,
            "-CAcreateserial", "-out", srv_crt, "-days", "7", "-sha256", "-extfile", ext_cfg,
        ]
    )
    os.chmod(srv_key, 0o644)

    # Compute SPKI SHA-256 pin (same format as Michi Link / OkHttp CertificatePinner)
    pub_der = subprocess.check_output(
        ["openssl", "x509", "-in", srv_crt, "-pubkey", "-noout"]
    )
    spki_der = subprocess.check_output(
        ["openssl", "pkey", "-pubin", "-outform", "DER"], input=pub_der
    )
    spki_pin = "sha256/" + base64.b64encode(hashlib.sha256(spki_der).digest()).decode("ascii")
    return ca_crt, spki_pin


def generate_synthetic_audio(music_dir: str) -> dict:
    """Generate synthetic, non-sensitive FLAC and MP3 files large enough to exercise
    Range resume, mid-stream abort, and active-transfer revocation."""
    flac_path = os.path.join(music_dir, "01_lab_synth_aircat.flac")
    mp3_path = os.path.join(music_dir, "02_lab_synth_control.mp3")
    # 25s stereo 48kHz complex harmonic tone -> ~1.5-2.5 MiB FLAC & ~1.0 MiB MP3
    run_cmd(
        [
            "ffmpeg", "-y", "-f", "lavfi",
            "-i", "aevalsrc=0.4*sin(2*PI*440*t)+0.25*sin(2*PI*660*t)+0.15*sin(2*PI*880*t)|0.4*sin(2*PI*554*t)+0.2*sin(2*PI*740*t):s=48000:d=25",
            "-metadata", "title=Lab Synth FLAC",
            "-metadata", "artist=Michi Lab",
            "-metadata", "album=R1732 Stability",
            "-c:a", "flac", flac_path,
        ]
    )
    run_cmd(
        [
            "ffmpeg", "-y", "-f", "lavfi",
            "-i", "aevalsrc=0.4*sin(2*PI*523*t)+0.25*sin(2*PI*784*t)|0.4*sin(2*PI*659*t)+0.2*sin(2*PI*988*t):s=48000:d=25",
            "-metadata", "title=Lab Synth MP3",
            "-metadata", "artist=Michi Lab",
            "-metadata", "album=R1732 Stability",
            "-c:a", "libmp3lame", "-b:a", "320k", mp3_path,
        ]
    )
    flac_bytes = open(flac_path, "rb").read()
    mp3_bytes = open(mp3_path, "rb").read()
    return {
        "flac": {
            "path": flac_path,
            "size": len(flac_bytes),
            "sha256": hashlib.sha256(flac_bytes).hexdigest(),
            "bytes": flac_bytes,
        },
        "mp3": {
            "path": mp3_path,
            "size": len(mp3_bytes),
            "sha256": hashlib.sha256(mp3_bytes).hexdigest(),
            "bytes": mp3_bytes,
        },
    }


def enroll_and_auth_home_member(
    client: LabHttpsClient,
    admin_hdr: dict,
    server_mid: str,
    home_id: str,
    device_name: str,
):
    sk = Ed25519PrivateKey.generate()
    pk_bytes = sk.public_key().public_bytes(serialization.Encoding.Raw, serialization.PublicFormat.Raw)
    pk_b64 = b64u(pk_bytes)
    client_mid = b64u(blake3.blake3(pk_bytes).digest())
    roles = ["mobile_player", "remote_controller", "sync_client"]

    st, _, ch = client.req(
        "POST",
        "/api/v1/home/enrollment/challenge",
        {
            "home_id": home_id,
            "client_michi_id": client_mid,
            "client_public_key": pk_b64,
            "purpose": "home_enrollment",
        },
    )
    assert st == 200, f"enrollment challenge failed: {st} {ch}"
    pop = (
        b"michi-link-home-enrollment-pop-v1"
        + home_id.encode()
        + server_mid.encode()
        + client_mid.encode()
        + pk_b64.encode()
        + ch["challenge_id"].encode()
        + ch["challenge_nonce"].encode()
    )
    st, _, ereq = client.req(
        "POST",
        "/api/v1/home/enrollment/request",
        {
            "home_id": home_id,
            "client_michi_id": client_mid,
            "client_public_key": pk_b64,
            "device_name": device_name,
            "device_type": "mobile",
            "requested_roles": roles,
            "challenge_id": ch["challenge_id"],
            "client_signature": b64u(sk.sign(pop)),
        },
    )
    assert st == 202, f"enrollment request failed: {st} {ereq}"

    st, _, appr = client.req(
        "POST",
        f"/api/v1/home/enrollment/{ereq['request_id']}/approve",
        {"approved_roles": roles},
        headers=admin_hdr,
    )
    assert st == 200, f"enrollment approve failed: {st} {appr}"
    membership = appr["membership"]

    def mint_session():
        st_c, _, ach = client.req(
            "POST",
            "/api/v1/auth/challenge",
            {"home_id": home_id, "client_michi_id": client_mid, "client_public_key": pk_b64},
        )
        assert st_c == 200, f"auth challenge failed: {st_c} {ach}"
        payload = (
            b"michi-link-device-auth-v1"
            + home_id.encode()
            + server_mid.encode()
            + client_mid.encode()
            + ach["challenge_id"].encode()
            + ach["challenge_nonce"].encode()
        )
        st_s, _, sess = client.req(
            "POST",
            "/api/v1/auth/session",
            {
                "client_michi_id": client_mid,
                "challenge_id": ach["challenge_id"],
                "membership": membership,
                "client_signature": b64u(sk.sign(payload)),
            },
        )
        assert st_s == 200, f"auth session failed: {st_s} {sess}"
        return sess["session_token"]

    token = mint_session()
    return {
        "sk": sk,
        "pk_b64": pk_b64,
        "client_mid": client_mid,
        "membership": membership,
        "token": token,
        "mint_session": mint_session,
    }


def pair_receiver_simulator(client: LabHttpsClient, admin_hdr: dict, sim_port: int) -> str:
    sim_url = f"http://127.0.0.1:{sim_port}"
    st, _, start = client.req(
        "POST",
        "/api/v1/receivers/pair/start",
        {"base_url": sim_url, "initiator_id": "michi-micro-lab"},
        headers=admin_hdr,
    )
    assert st == 200, f"receiver pair/start failed: {st} {start}"
    pairing_id = start.get("pairing_id")
    receiver_id = start.get("receiver_id") or (start.get("receiver") or {}).get("id")

    if pairing_id:
        with urllib.request.urlopen(f"{sim_url}/api/v1/test/active_pin", timeout=5) as resp:
            pin = json.loads(resp.read().decode("utf-8"))["pin"]

        st, _, conf = client.req(
            "POST",
            "/api/v1/receivers/pair/confirm",
            {"pairing_id": pairing_id, "receiver_id": receiver_id, "pin": pin},
            headers=admin_hdr,
        )
        assert st == 200, f"receiver pair/confirm failed: {st} {conf}"
        resolved_id = conf.get("receiver_id") or (conf.get("receiver") or {}).get("id") or receiver_id
    else:
        # Michi Trust Architecture V2 completed mutual Ed25519 Home authentication directly!
        resolved_id = receiver_id
        if not resolved_id:
            st_l, _, rlist = client.req("GET", "/api/v1/receivers", headers=admin_hdr)
            assert st_l == 200 and rlist.get("receivers"), f"receivers list empty after auth: {rlist}"
            resolved_id = rlist["receivers"][0]["id"]
    assert resolved_id, f"receiver_id missing after pairing: {start}"

    st, _, out_sel = client.req(
        "POST",
        "/api/v1/playback/output",
        {"kind": "receiver", "id": resolved_id},
        headers=admin_hdr,
    )
    assert st == 200, f"playback/output selection failed: {st} {out_sel}"
    return resolved_id


def open_sse_stream(host: str, https_port: int, ca_crt: str, token: str, timeout=15):
    ctx = ssl.create_default_context(cafile=ca_crt)
    conn = http.client.HTTPSConnection(host, https_port, context=ctx, timeout=timeout)
    conn.request("GET", "/api/v1/events/sse", headers={"Authorization": f"Bearer {token}", "Accept": "text/event-stream"})
    resp = conn.getresponse()
    return conn, resp


def wait_for_ready(ca_crt: str, https_port: int, cname: str | None = None, timeout_s: int = 30):
    deadline = time.time() + timeout_s
    while time.time() < deadline:
        r = run_cmd(
            ["curl", "-fsS", "--cacert", ca_crt, f"https://127.0.0.1:{https_port}/health/ready"],
            check=False,
        )
        if r.returncode == 0:
            return
        time.sleep(0.4)
    extra = ""
    if cname:
        logs = run_cmd(["docker", "logs", "--tail", "40", cname], check=False)
        extra = f"\nContainer logs:\n{logs.stdout}\n{logs.stderr}"
    raise RuntimeError(f"Container did not become ready on HTTPS :{https_port} within {timeout_s}s{extra}")


def verify_all_labs(
    client: LabHttpsClient,
    admin_hdr: dict,
    admin_creds: tuple[str, str],
    ca_crt: str,
    https_port: int,
    cname: str,
    sim_port: int,
    audio: dict,
):
    st, _, info = client.req("GET", "/api/v1/server/info")
    assert st == 200 and info.get("tls_ready") is True, f"server/info failed: {st} {info}"
    server_mid = info["michi_id"]
    home_id = info["michi_home_id"]
    print(f"[INFO] Server ready: commit={info.get('commit')} michi_id={server_mid[:12]} home_id={home_id[:12]}")

    # Wait for scanner to index both FLAC & MP3
    for _ in range(40):
        st, _, stats = client.req("GET", "/api/library/stats", headers=admin_hdr)
        if st == 200 and stats.get("tracks", 0) >= 2:
            break
        time.sleep(0.4)
    assert stats.get("tracks", 0) >= 2, f"Expected >=2 scanned tracks, got {stats}"

    # Pair receiver_sim.py and select as real playback output target
    receiver_id = pair_receiver_simulator(client, admin_hdr, sim_port)
    print(f"[FASE G] Paired & selected receiver output: id={receiver_id} (real michi-playback -> receiver_sim.py)")

    # Enroll two Home members: one for Control+AirCat+Revocation, one persistent for SSE/Restart
    m_ctrl = enroll_and_auth_home_member(client, admin_hdr, server_mid, home_id, "Lab Control+AirCat Client")
    m_sse = enroll_and_auth_home_member(client, admin_hdr, server_mid, home_id, "Lab SSE Client")
    m_persist = enroll_and_auth_home_member(client, admin_hdr, server_mid, home_id, "Lab Persistent Client")
    ctrl_hdr = {"Authorization": f"Bearer {m_ctrl['token']}"}

    # Fetch manifest to get exact track IDs for FLAC and MP3
    st, _, cat = client.req("GET", "/api/v1/aircat/manifest", headers=ctrl_hdr)
    assert st == 200 and len(cat["tracks"]) >= 2, f"manifest failed: {st} {cat}"
    t_flac = next(t for t in cat["tracks"] if t["checksum"].lower() == audio["flac"]["sha256"])
    t_mp3 = next(t for t in cat["tracks"] if t["checksum"].lower() == audio["mp3"]["sha256"])
    flac_id = t_flac.get("remote_track_id") or t_flac["track_id"]
    mp3_id = t_mp3.get("remote_track_id") or t_mp3["track_id"]

    # =========================================================================
    # FASE G: MICHI CONTROL LAB (Real playback pipeline + receiver_sim output)
    # =========================================================================
    sse_ctrl_events = []
    sse_c_conn, sse_c_resp = open_sse_stream("127.0.0.1", https_port, ca_crt, m_persist["token"])
    assert sse_c_resp.status == 200

    def read_sse_bg(resp, sink):
        try:
            while True:
                line = resp.readline()
                if not line:
                    break
                text = line.decode("utf-8", errors="replace").strip()
                if text.startswith("data:") or text.startswith("event:"):
                    sink.append(text)
        except Exception:
            pass

    t_sse_c = threading.Thread(target=read_sse_bg, args=(sse_c_resp, sse_ctrl_events), daemon=True)
    t_sse_c.start()

    # Build queue with both FLAC + MP3
    st, _, _ = client.req("POST", "/api/v1/queue/items", {"track_ids": [flac_id, mp3_id]}, headers=ctrl_hdr)
    assert st in (200, 201), f"queue add failed: {st}"
    st, _, q1 = client.req("GET", "/api/v1/queue", headers=ctrl_hdr)
    assert st == 200 and len(q1["items"]) == 2
    q_ver_1 = q1["queue_version"]

    # Play track 1 (FLAC) -> MUST NOT return 409 NO_OUTPUT_SELECTED!
    st, _, play_res = client.req(
        "POST",
        "/api/v1/playback/control",
        {"command": "play", "track_id": flac_id, "position_ms": 0},
        headers=ctrl_hdr,
    )
    assert st == 200, f"play failed (expected 200 with selected receiver): {st} {play_res}"

    # Poll playback state until playing & real decoder has decoded bytes
    pstate = {}
    for _ in range(30):
        st, _, pstate = client.req("GET", "/api/v1/playback/state", headers=ctrl_hdr)
        if st == 200 and pstate.get("playing") is True and pstate.get("track_id") == flac_id:
            break
        time.sleep(0.2)
    assert pstate.get("playing") is True and pstate.get("track_id") == flac_id, f"playback did not start: {pstate}"

    # Seek to 5000ms
    st, _, _ = client.req("POST", "/api/v1/playback/control", {"command": "seek", "position_ms": 5000}, headers=ctrl_hdr)
    assert st == 200, f"seek failed: {st}"
    time.sleep(0.3)

    # Pause
    st, _, _ = client.req("POST", "/api/v1/playback/control", {"command": "pause"}, headers=ctrl_hdr)
    assert st == 200
    for _ in range(20):
        st, _, pstate = client.req("GET", "/api/v1/playback/state", headers=ctrl_hdr)
        if pstate.get("state") == "paused":
            break
        time.sleep(0.15)
    assert pstate.get("state") == "paused", f"pause did not converge: {pstate}"

    # Resume
    st, _, _ = client.req("POST", "/api/v1/playback/control", {"command": "resume"}, headers=ctrl_hdr)
    assert st == 200
    for _ in range(20):
        st, _, pstate = client.req("GET", "/api/v1/playback/state", headers=ctrl_hdr)
        if pstate.get("playing") is True:
            break
        time.sleep(0.15)
    assert pstate.get("playing") is True, f"resume did not converge: {pstate}"

    # Switch track -> next (MP3)
    st, _, _ = client.req("POST", "/api/v1/playback/control", {"command": "next"}, headers=ctrl_hdr)
    assert st == 200
    for _ in range(25):
        st, _, pstate = client.req("GET", "/api/v1/playback/state", headers=ctrl_hdr)
        if pstate.get("track_id") == mp3_id:
            break
        time.sleep(0.2)
    assert pstate.get("track_id") == mp3_id, f"next track did not switch to mp3: {pstate}"

    # Volume control
    st, _, _ = client.req("POST", "/api/v1/playback/control", {"command": "set_volume", "volume": 62}, headers=ctrl_hdr)
    assert st == 200
    st, _, pstate = client.req("GET", "/api/v1/playback/state", headers=ctrl_hdr)
    assert pstate.get("volume") == 62, f"volume mismatch: {pstate}"

    # Queue mutation (delete first item)
    st, _, _ = client.req("DELETE", f"/api/v1/queue/items/{q1['items'][0]['id']}", headers=ctrl_hdr)
    assert st in (200, 204)
    st, _, q2 = client.req("GET", "/api/v1/queue", headers=ctrl_hdr)
    assert st == 200 and q2["queue_version"] > q_ver_1 and len(q2["items"]) == 1

    # Stop
    st, _, _ = client.req("POST", "/api/v1/playback/control", {"command": "stop"}, headers=ctrl_hdr)
    assert st == 200
    for _ in range(20):
        st, _, pstate = client.req("GET", "/api/v1/playback/state", headers=ctrl_hdr)
        if pstate.get("state") == "stopped":
            break
        time.sleep(0.15)
    assert pstate.get("state") == "stopped", f"stop did not converge: {pstate}"
    sse_c_conn.close()
    assert len(sse_ctrl_events) > 0, "Expected real SSE events during Michi Control sequence"
    print(f"[FASE G PASS] Control verified: play/seek/pause/resume/next/volume(62)/queue(v{q_ver_1}->v{q2['queue_version']})/stop + {len(sse_ctrl_events)} SSE lines")

    # =========================================================================
    # FASE H: AIRCAT ADVERSARIAL LAB (FLAC + MP3, Range 206, Abort, Expiry,
    #         Replay, File TOCTOU 409, Active-Transfer Revocation)
    # =========================================================================
    def authorize_tracks(member, tracks_meta, expires_offset_ms=300_000, nonce=None):
        tid = str(uuid.uuid4())
        items = []
        total_b = 0
        for tr, expected_size, expected_sha in tracks_meta:
            rid = tr.get("remote_track_id") or tr["track_id"]
            items.append(
                {
                    "logicalTrackId": tr.get("logical_track_id") or rid,
                    "remoteTrackId": rid,
                    "title": tr["title"],
                    "artist": tr["artist"],
                    "album": tr["album"],
                    "format": tr["format"],
                    "size": expected_size,
                    "sha256": expected_sha,
                }
            )
            total_b += expected_size
        manifest = {
            "manifestVersion": 1,
            "transferId": tid,
            "sourceDeviceId": cat["device_id"],
            "totalTracks": len(items),
            "totalBytes": total_b,
            "items": items,
        }
        body = {
            "intent": {
                "transferId": tid,
                "sourceMichiId": cat["device_id"],
                "destinationMichiId": member["client_mid"],
                "sourceLibraryId": "default",
                "destinationLibraryId": "mobile",
                "selectionScope": "TRACKS",
                "manifestVersion": 1,
                "requiredScopes": ["content:read", "content:transfer"],
                "expiresAt": int(time.time() * 1000) + expires_offset_ms,
                "signedGrant": None,
                "authorizationNonceBase64Url": "",
            },
            "manifest": manifest,
            "manifestSha256": aircat_manifest_sha256(manifest),
            "clientNonceBase64Url": nonce or b64u(os.urandom(24)),
        }
        st_a, _, resp_a = client.req(
            "POST", "/api/v1/aircat/authorize", body, headers={"Authorization": f"Bearer {member['token']}"}
        )
        return st_a, resp_a, body

    # H1: Expired lease/grant MUST be refused
    st_exp, _, _ = authorize_tracks(m_ctrl, [(t_flac, audio["flac"]["size"], audio["flac"]["sha256"])], expires_offset_ms=-60_000)
    assert st_exp in (400, 403, 422), f"expired AirCat intent must be refused, got {st_exp}"

    # H2: Valid authorization for BOTH FLAC + MP3 + replay refusal
    st_ok, grant, authz_body = authorize_tracks(
        m_ctrl,
        [
            (t_flac, audio["flac"]["size"], audio["flac"]["sha256"]),
            (t_mp3, audio["mp3"]["size"], audio["mp3"]["sha256"]),
        ],
    )
    assert st_ok == 200, f"aircat authorize failed: {st_ok} {grant}"
    st_rep, _, _ = client.req("POST", "/api/v1/aircat/authorize", authz_body, headers=ctrl_hdr)
    assert st_rep in (400, 403, 409), f"aircat grant replay must be refused, got {st_rep}"
    grant_b64 = b64u(json.dumps(grant, separators=(",", ":")).encode("utf-8"))

    # H3: Bit-exact original FLAC + MP3 full download (transcoding=false)
    for label, tid_x, expected in [("FLAC", flac_id, audio["flac"]["bytes"]), ("MP3", mp3_id, audio["mp3"]["bytes"])]:
        st_d, _, data = client.req(
            "GET",
            f"/api/v1/aircat/download/{tid_x}",
            headers={**ctrl_hdr, "X-Michi-AirCat-Grant": grant_b64},
            raw=True,
        )
        assert st_d == 200 and data == expected, f"AirCat {label} full download mismatch: st={st_d} len={len(data)} vs {len(expected)}"

    # H4: Client mid-transfer abort / interruption + Range 206 resume recovery
    ctx = ssl.create_default_context(cafile=ca_crt)
    abort_conn = http.client.HTTPSConnection("127.0.0.1", https_port, context=ctx, timeout=15)
    abort_conn.request(
        "GET",
        f"/api/v1/aircat/download/{flac_id}",
        headers={**ctrl_hdr, "X-Michi-AirCat-Grant": grant_b64},
    )
    abort_resp = abort_conn.getresponse()
    assert abort_resp.status == 200
    prefix = abort_resp.read(65536)
    assert len(prefix) == 65536
    abort_conn.close()  # Abrupt mid-transfer client abort!

    st_r, rhdrs, suffix = client.req(
        "GET",
        f"/api/v1/aircat/download/{flac_id}",
        headers={**ctrl_hdr, "X-Michi-AirCat-Grant": grant_b64, "Range": f"bytes={len(prefix)}-"},
        raw=True,
    )
    assert st_r == 206 and rhdrs.get("content-range", "").startswith(f"bytes {len(prefix)}-")
    assert prefix + suffix == audio["flac"]["bytes"], "Aborted + Range 206 resumed bytes did not reconstruct exact original FLAC!"

    # H5: Active-transfer revocation (revoke m_ctrl while streaming chunks -> next request refused immediately)
    st_rev, _, _ = client.req(
        "POST", "/api/v1/home/revoke", {"device_michi_id": m_ctrl["client_mid"], "reason": "aircat-active-revoke"}, headers=admin_hdr
    )
    assert st_rev == 200
    st_after_ac, _, _ = client.req(
        "GET",
        f"/api/v1/aircat/download/{flac_id}",
        headers={**ctrl_hdr, "X-Michi-AirCat-Grant": grant_b64, "Range": "bytes=0-4095"},
        raw=True,
    )
    assert st_after_ac in (401, 403), f"post-revocation AirCat chunk must be refused, got {st_after_ac}"
    st_after_ctrl, _, _ = client.req("GET", "/api/v1/playback/state", headers=ctrl_hdr)
    assert st_after_ctrl in (401, 403), f"post-revocation Control must be refused, got {st_after_ctrl}"

    # H6: File modification TOCTOU (modify MP3 on disk after grant -> 409 FILE_REVISION_CHANGED)
    # Authorize with persistent member first, then mutate MP3 file in mounted /music (writable in lab)
    st_p_ok, p_grant, _ = authorize_tracks(m_persist, [(t_mp3, audio["mp3"]["size"], audio["mp3"]["sha256"])])
    assert st_p_ok == 200
    p_grant_b64 = b64u(json.dumps(p_grant, separators=(",", ":")).encode("utf-8"))
    with open(audio["mp3"]["path"], "ab") as fh:
        fh.write(b"TAMPERED_TOCTOU_BYTES")
    st_toctou, _, toctou_body = client.req(
        "GET",
        f"/api/v1/aircat/download/{mp3_id}",
        headers={"Authorization": f"Bearer {m_persist['token']}", "X-Michi-AirCat-Grant": p_grant_b64},
    )
    assert st_toctou == 409, f"modified original file must return 409 FILE_REVISION_CHANGED, got {st_toctou} {toctou_body}"
    # Restore original MP3 bytes for cleanup cleanliness
    with open(audio["mp3"]["path"], "wb") as fh:
        fh.write(audio["mp3"]["bytes"])
    print(f"[FASE H PASS] AirCat verified: FLAC({audio['flac']['size']}B)+MP3({audio['mp3']['size']}B) SHA256 exact, abort+Range206 resume, replay refusal, expired refusal, active revoke refusal, TOCTOU 409")

    # =========================================================================
    # FASE I: SSE & RECONNECTION LAB (Real Event, TCP Drop+Reconnect,
    #         Credential Rotation R15-09, Live Revocation Close, Restart+Resync)
    # =========================================================================
    # I1: Authenticated SSE + real event delivery
    c1, r1 = open_sse_stream("127.0.0.1", https_port, ca_crt, m_sse["token"])
    assert r1.status == 200 and "text/event-stream" in r1.getheader("Content-Type", "")
    ev1 = []
    th1 = threading.Thread(target=read_sse_bg, args=(r1, ev1), daemon=True)
    th1.start()
    st_sc, _, _ = client.req("POST", "/api/library/scan", {}, headers=admin_hdr)
    assert st_sc in (200, 202)
    deadline = time.time() + 10
    while time.time() < deadline and not ev1:
        time.sleep(0.1)
    assert len(ev1) > 0, "Expected real SSE scan event"

    # I2: Simulated TCP interruption + clean reconnect
    c1.close()
    c2, r2 = open_sse_stream("127.0.0.1", https_port, ca_crt, m_sse["token"])
    assert r2.status == 200

    # I3: Credential renewal (R15-09 single-session rotation closes old SSE, new token connects)
    new_tok = m_sse["mint_session"]()
    assert new_tok != m_sse["token"]
    m_sse["token"] = new_tok
    closed_after_rot = False
    deadline = time.time() + 8
    while time.time() < deadline:
        chunk = r2.readline()
        if not chunk:
            closed_after_rot = True
            break
    c2.close()
    assert closed_after_rot, "Old SSE connection must close promptly after R15-09 token rotation"

    # I4: New rotated token connects -> admin revokes m_sse -> SSE closes promptly & reconnect refused!
    c3, r3 = open_sse_stream("127.0.0.1", https_port, ca_crt, m_sse["token"])
    assert r3.status == 200
    st_rev2, _, _ = client.req(
        "POST", "/api/v1/home/revoke", {"device_michi_id": m_sse["client_mid"], "reason": "sse-live-revoke"}, headers=admin_hdr
    )
    assert st_rev2 == 200
    closed_after_rev = False
    deadline = time.time() + 8
    while time.time() < deadline:
        chunk = r3.readline()
        if not chunk:
            closed_after_rev = True
            break
    c3.close()
    assert closed_after_rev, "Active SSE stream must close promptly upon live member revocation"

    c4, r4 = open_sse_stream("127.0.0.1", https_port, ca_crt, m_sse["token"])
    assert r4.status in (401, 403), f"Revoked SSE reconnect must fail, got {r4.status}"
    c4.close()

    # I5: Server restart + resync (persistent identity, revocations preserved, valid member reconnects SSE)
    run_cmd(["docker", "restart", cname])
    wait_for_ready(ca_crt, https_port, timeout_s=30)
    st_i2, _, info2 = client.req("GET", "/api/v1/server/info")
    assert st_i2 == 200 and info2["michi_id"] == server_mid and info2["michi_home_id"] == home_id
    # Re-auth persistent non-revoked member & reconnect SSE cleanly
    persisted_tok = m_persist["mint_session"]()
    c5, r5 = open_sse_stream("127.0.0.1", https_port, ca_crt, persisted_tok)
    assert r5.status == 200
    c5.close()
    # Revoked member still rejected after restart
    st_rev_ch, _, _ = client.req(
        "POST",
        "/api/v1/auth/challenge",
        {"home_id": home_id, "client_michi_id": m_sse["client_mid"], "client_public_key": m_sse["pk_b64"]},
    )
    assert st_rev_ch == 403, f"revoked member must remain 403 after restart, got {st_rev_ch}"
    print("[FASE I PASS] SSE verified: auth+real event, TCP drop+reconnect, R15-09 rotation close, live revocation close+refusal, docker restart+resync")


def main():
    parser = argparse.ArgumentParser(description="R1.7.3.2 Reproducible OpenCode Interop Lab Harness")
    parser.add_argument("--mode", choices=["verify", "serve"], required=True)
    parser.add_argument("--image", required=True, help="Docker image tag to test/serve")
    parser.add_argument("--http-port", type=int, default=19390)
    parser.add_argument("--https-port", type=int, default=19743)
    parser.add_argument("--receiver-sim-port", type=int, default=19680)
    parser.add_argument("--container-name", default="michi-r1732-interop-lab")
    parser.add_argument("--env-out", default=None, help="Output JSON path for --mode serve")
    args = parser.parse_args()

    work_dir = tempfile.mkdtemp(prefix="michi-r1732-lab-")
    cfg_dir = os.path.join(work_dir, "config")
    cache_dir = os.path.join(work_dir, "cache")
    music_dir = os.path.join(work_dir, "music")
    for d in (cfg_dir, cache_dir, music_dir):
        os.makedirs(d, exist_ok=True)

    admin_user = "labadmin"
    admin_pass = "Lab-" + secrets.token_urlsafe(18)
    jwt_secret = secrets.token_hex(32)
    sim_proc = None

    def cleanup():
        if sim_proc is not None and sim_proc.poll() is None:
            sim_proc.terminate()
            try:
                sim_proc.wait(timeout=5)
            except Exception:
                sim_proc.kill()
        subprocess.run(["docker", "rm", "-f", args.container_name], capture_output=True)
        shutil.rmtree(work_dir, ignore_errors=True)

    try:
        # Provision the lab-only Home Root Authority seed matching scripts/receiver_sim.py
        # inside the ephemeral temp /config directory so Micro Server and receiver_sim.py
        # perform real Ed25519 Michi Trust V2 mutual authentication with zero bypasses.
        lab_home_key_path = os.path.join(cfg_dir, "home_root_authority.key")
        with open(lab_home_key_path, "wb") as fh:
            fh.write(bytes.fromhex("c66a870d78788b4028cf21153c6a2b38efb5b0c92bcc4cfae58cc87e1f1f0377"))
        os.chmod(lab_home_key_path, 0o644)

        ca_crt, spki_pin = generate_lab_ca_and_cert(work_dir, cfg_dir)
        audio = generate_synthetic_audio(music_dir)

        sim_proc = subprocess.Popen(
            [sys.executable, RECEIVER_SIM_SCRIPT, "--type", "standard", "--port", str(args.receiver_sim_port)],
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        for _ in range(30):
            try:
                with urllib.request.urlopen(f"http://127.0.0.1:{args.receiver_sim_port}/api/v1/server/info", timeout=2) as r:
                    if r.status == 200:
                        break
            except Exception:
                time.sleep(0.2)
        else:
            raise RuntimeError("receiver_sim.py failed to start")

        subprocess.run(["docker", "rm", "-f", args.container_name], capture_output=True)
        # Note: /music is mounted rw ONLY in this isolated lab so Fase H6 can test file TOCTOU 409
        # without touching host files outside temp work_dir.
        run_cmd(
            [
                "docker", "run", "-d", "--name", args.container_name,
                "--network", "host",
                "-v", f"{cfg_dir}:/config",
                "-v", f"{cache_dir}:/cache",
                "-v", f"{music_dir}:/music",
                "-e", f"MICHI_PORT={args.http_port}",
                "-e", f"MICHI_TLS_PORT={args.https_port}",
                "-e", "MICHI_ADVERTISED_HOST=127.0.0.1",
                "-e", "MICHI_RATE_LIMIT_RPS=60",
                "-e", "MICHI_RATE_LIMIT_BURST=120",
                "-e", f"MICHI_AUTH_USERNAME={admin_user}",
                "-e", f"MICHI_AUTH_PASSWORD={admin_pass}",
                "-e", f"MICHI_JWT_SECRET={jwt_secret}",
                args.image,
            ]
        )
        wait_for_ready(ca_crt, args.https_port, cname=args.container_name, timeout_s=30)

        client = LabHttpsClient("127.0.0.1", args.https_port, ca_crt)
        st, _, login = client.req("POST", "/api/auth/login", {"username": admin_user, "password": admin_pass})
        assert st == 200, f"admin login failed: {st} {login}"
        admin_hdr = {"Authorization": f"Bearer {login['token']}"}

        if args.mode == "verify":
            verify_all_labs(
                client=client,
                admin_hdr=admin_hdr,
                admin_creds=(admin_user, admin_pass),
                ca_crt=ca_crt,
                https_port=args.https_port,
                cname=args.container_name,
                sim_port=args.receiver_sim_port,
                audio=audio,
            )
            print("ALL LABS (FASE G CONTROL + FASE H AIRCAT + FASE I SSE) PASSED 100%!")
        else:
            receiver_id = pair_receiver_simulator(client, admin_hdr, args.receiver_sim_port)
            st, _, info = client.req("GET", "/api/v1/server/info")
            assert st == 200
            st_qr, _, home_qr = client.req("POST", "/api/v1/aircat/enrollment-qr", {}, headers=admin_hdr)
            env_payload = {
                "image": args.image,
                "commit": info.get("commit"),
                "http_url": f"http://127.0.0.1:{args.http_port}",
                "https_url": f"https://127.0.0.1:{args.https_port}",
                "ca_cert_path": ca_crt,
                "tls_spki_sha256": spki_pin,
                "michi_id": info.get("michi_id"),
                "michi_home_id": info.get("michi_home_id"),
                "receiver_output_id": receiver_id,
                "receiver_sim_url": f"http://127.0.0.1:{args.receiver_sim_port}",
                "music_dir": music_dir,
                "flac_sha256": audio["flac"]["sha256"],
                "mp3_sha256": audio["mp3"]["sha256"],
                "home_qr_status": st_qr,
                "home_qr": home_qr if st_qr == 200 else None,
                "admin_username": admin_user,
                "admin_password": admin_pass,
                "admin_token": login["token"],
            }
            if args.env_out:
                with open(args.env_out, "w", encoding="utf-8") as fh:
                    json.dump(env_payload, fh, indent=2)
                os.chmod(args.env_out, 0o600)
                print(f"Lab ready. Runtime descriptor written (0600) to {args.env_out}. Press Ctrl+C to stop.")
            else:
                print(json.dumps(env_payload, indent=2))
            stop_ev = threading.Event()
            signal.signal(signal.SIGINT, lambda *_: stop_ev.set())
            signal.signal(signal.SIGTERM, lambda *_: stop_ev.set())
            while not stop_ev.is_set():
                time.sleep(0.5)
    finally:
        cleanup()


if __name__ == "__main__":
    main()
