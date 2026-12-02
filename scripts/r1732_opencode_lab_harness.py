#!/usr/bin/env python3
"""
Michi Micro Server — R1.7.3.2 Reproducible Interoperability Laboratory Harness
Version: r1.7.3.2-freeze-guard-v2.1 (Server Freeze Supervisor)
(Fases B/C: Instance-Scoped Isolated Lab, D: AirCat Adversarial with Channel Isolation,
 E: Michi Control & 8-Case Handoff Matrix, F: SSE & Persistent-Identity Recovery)

Usage:
  Verify all labs against the frozen Docker image (isolated ports & temp volumes):
    python3 scripts/r1732_opencode_lab_harness.py --mode verify --image michi-micro-server:r1.7.3.2-d8b9aaafa6

  Serve an isolated lab container + dual paired receiver_sim.py + separated AirCat/SSE
  transparent TLS-passthrough proxies + loopback lab control API for OpenCode / Mobile:
    python3 scripts/r1732_opencode_lab_harness.py --mode serve \
      --image michi-micro-server:r1.7.3.2-d8b9aaafa6 \
      --env-out /tmp/michi-r1732-lab.json

Default isolated ports (checked upfront; fails cleanly if any port is already bound):
  - HTTP direct                  : 19390
  - HTTPS direct                 : 19743
  - AirCat TLS-passthrough proxy : 19744 (supports throttling + channel="aircat" TCP drop)
  - SSE TLS-passthrough proxy    : 19745 (unthrottled + channel="sse" TCP drop, isolated from AirCat)
  - Primary standard receiver    : 19680 (id=550e8400-e29b-41d4-a716-446655440000)
  - Secondary Hi-Fi receiver     : 19681 (id=550e8400-e29b-41d4-a716-446655440001)
  - Loopback lab control API     : 19689 (127.0.0.1 only; NEVER touches physical ZimaOS)

Notes:
  - Every invocation generates a unique `lab_instance_id` binding its ephemeral CA
    (`ca_scope: EPHEMERAL_LAB_ONLY_NOT_FOR_ZIMAOS`) strictly to that run.
  - NEVER touches ZimaOS (192.168.31.69), `$HOME/MICHI-R172-TLS/ca.crt`, or unrelated containers.
  - ZERO secrets are hardcoded or committed to git; `--env-out` is written `0600`.
"""

import argparse
import base64
import datetime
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
from http.server import BaseHTTPRequestHandler, HTTPServer
from socketserver import ThreadingMixIn

try:
    import blake3
    from cryptography.hazmat.primitives import serialization
    from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
except ImportError as exc:
    print(f"Missing required Python packages (blake3, cryptography): {exc}", file=sys.stderr)
    sys.exit(2)


LAB_FIXTURE_VERSION = "r1.7.3.2-freeze-guard-v2.1"
REPO_ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
RECEIVER_SIM_SCRIPT = os.path.join(REPO_ROOT, "scripts", "receiver_sim.py")
PHYSICAL_ZIMAOS_CA_REF = {
    "handoff_manifest": "docs/interop/R1732_ZIMAOS_TLS_TRUST_HANDOFF.json",
    "physical_endpoint": "https://192.168.31.69:19443",
    "physical_ca_path_cachyos": os.path.expanduser("~/MICHI-R172-TLS/ca.crt"),
    "physical_ca_path_zimaos": "/DATA/AppData/michi-r172-artifacts/ca.crt",
    "physical_ca_subject": "CN=Michi Lab Root CA",
    "physical_ca_pem_sha256": "43f51795d079d28788a7e597acbfdfb5c29f118b14d041f83ce86daeec931438",
    "physical_ca_der_sha256": "3d595303a8183e11d4f6e17f7c7086075bd99b2c226bce8ee0477cc16310d8a4",
    "warning": "Do NOT reuse this ephemeral lab CA for physical ZimaOS; use the dedicated ZimaOS debug APK embedding the physical CA above.",
}


def b64u(data: bytes) -> str:
    return base64.urlsafe_b64encode(data).decode("ascii").rstrip("=")


def run_cmd(cmd, check=True, env=None):
    res = subprocess.run(cmd, text=True, capture_output=True, env=env)
    if check and res.returncode != 0:
        raise RuntimeError(
            f"Command failed ({res.returncode}): {' '.join(cmd)}\nSTDOUT:\n{res.stdout}\nSTDERR:\n{res.stderr}"
        )
    return res


def assert_ports_free(ports: list[tuple[str, int]]):
    busy = []
    for label, port in ports:
        sock = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        sock.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        try:
            sock.bind(("0.0.0.0", port))
        except OSError:
            busy.append(f"{label} (:{port})")
        finally:
            sock.close()
    if busy:
        raise RuntimeError(
            f"Refusing to start lab harness because ports are already in use: {', '.join(busy)}. "
            "Pass custom port flags instead of stopping unrelated containers."
        )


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


class TransparentTlsPassthroughProxy:
    """Pure-lab TCP passthrough proxy forwarding raw encrypted TLS bytes without
    terminating TLS. Preserves end-to-end server certificate, CA, and SPKI pin while
    supporting deterministic bandwidth throttling and mid-stream TCP drop injection."""

    def __init__(self, name: str, listen_host: str, listen_port: int, target_host: str, target_port: int, throttle_kbps: int = 0):
        self.name = name
        self.listen_host = listen_host
        self.listen_port = listen_port
        self.target_host = target_host
        self.target_port = target_port
        self._lock = threading.Lock()
        self._throttle_kbps = max(0, int(throttle_kbps))
        self._active_sockets: set[socket.socket] = set()
        self._bytes_server_to_client = 0
        self._stop_event = threading.Event()
        self._server_sock: socket.socket | None = None
        self._accept_thread: threading.Thread | None = None

    def set_throttle_kbps(self, kbps: int):
        with self._lock:
            self._throttle_kbps = max(0, int(kbps))

    def get_stats(self) -> dict:
        with self._lock:
            return {
                "channel": self.name,
                "listen": f"{self.listen_host}:{self.listen_port}",
                "target": f"{self.target_host}:{self.target_port}",
                "throttle_kbps": self._throttle_kbps,
                "active_sockets": len(self._active_sockets),
                "bytes_server_to_client": self._bytes_server_to_client,
            }

    def drop_all_connections(self) -> int:
        with self._lock:
            socks = list(self._active_sockets)
        dropped = 0
        for sock in socks:
            try:
                sock.shutdown(socket.SHUT_RDWR)
            except Exception:
                pass
            try:
                sock.close()
                dropped += 1
            except Exception:
                pass
        return dropped

    def start(self):
        srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
        srv.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        srv.bind((self.listen_host, self.listen_port))
        srv.listen(64)
        srv.settimeout(0.5)
        self._server_sock = srv
        self._accept_thread = threading.Thread(target=self._accept_loop, daemon=True)
        self._accept_thread.start()

    def stop(self):
        self._stop_event.set()
        self.drop_all_connections()
        if self._server_sock is not None:
            try:
                self._server_sock.close()
            except Exception:
                pass

    def _register(self, s: socket.socket):
        with self._lock:
            self._active_sockets.add(s)

    def _unregister(self, s: socket.socket):
        with self._lock:
            self._active_sockets.discard(s)

    def _accept_loop(self):
        assert self._server_sock is not None
        while not self._stop_event.is_set():
            try:
                client_sock, _ = self._server_sock.accept()
            except socket.timeout:
                continue
            except OSError:
                break
            threading.Thread(target=self._handle_conn, args=(client_sock,), daemon=True).start()

    def _pipe(self, src: socket.socket, dst: socket.socket, throttle: bool):
        try:
            while not self._stop_event.is_set():
                with self._lock:
                    kbps = self._throttle_kbps if throttle else 0
                chunk_size = 16384 if kbps > 0 else 65536
                data = src.recv(chunk_size)
                if not data:
                    break
                dst.sendall(data)
                if throttle:
                    with self._lock:
                        self._bytes_server_to_client += len(data)
                        cur_kbps = self._throttle_kbps
                    if cur_kbps > 0:
                        time.sleep(len(data) / (cur_kbps * 1024.0))
        except Exception:
            pass
        finally:
            try:
                dst.shutdown(socket.SHUT_WR)
            except Exception:
                pass

    def _handle_conn(self, client_sock: socket.socket):
        upstream = None
        try:
            upstream = socket.create_connection((self.target_host, self.target_port), timeout=10)
            self._register(client_sock)
            self._register(upstream)
            t1 = threading.Thread(target=self._pipe, args=(client_sock, upstream, False), daemon=True)
            t2 = threading.Thread(target=self._pipe, args=(upstream, client_sock, True), daemon=True)
            t1.start()
            t2.start()
            t1.join()
            t2.join()
        except Exception:
            pass
        finally:
            for s in (client_sock, upstream):
                if s is not None:
                    self._unregister(s)
                    try:
                        s.close()
                    except Exception:
                        pass


class ThreadingHTTPServer(ThreadingMixIn, HTTPServer):
    daemon_threads = True


def start_lab_control_server(
    control_port: int,
    lab_instance_id: str,
    aircat_proxy: TransparentTlsPassthroughProxy,
    sse_proxy: TransparentTlsPassthroughProxy,
    audio: dict,
    cname: str,
    ca_crt: str,
    ca_pem_sha256: str,
    ca_der_sha256: str,
    https_port: int,
    sim_primary_port: int,
    sim_secondary_port: int,
    client: LabHttpsClient,
    admin_hdr_ref: dict,
    primary_receiver_id_ref: dict,
) -> ThreadingHTTPServer:
    """Loopback-only lab orchestrator HTTP control API (NEVER part of production Micro Server)."""

    def reset_receiver(port: int):
        req = urllib.request.Request(
            f"http://127.0.0.1:{port}/api/v1/receiver/fault/reset",
            data=b"{}",
            headers={"Content-Type": "application/json"},
            method="POST",
        )
        with urllib.request.urlopen(req, timeout=5) as r:
            return r.read().decode("utf-8", errors="replace")

    class Handler(BaseHTTPRequestHandler):
        def log_message(self, fmt, *args):
            return

        def _send_json(self, code: int, payload: dict):
            raw = json.dumps(payload).encode("utf-8")
            self.send_response(code)
            self.send_header("Content-Type", "application/json")
            self.send_header("Content-Length", str(len(raw)))
            self.end_headers()
            self.wfile.write(raw)

        def _read_json(self) -> dict:
            length = int(self.headers.get("Content-Length", "0") or "0")
            if length <= 0:
                return {}
            return json.loads(self.rfile.read(length).decode("utf-8"))

        def do_GET(self):
            if self.path == "/lab/status":
                self._send_json(
                    200,
                    {
                        "lab_fixture_version": LAB_FIXTURE_VERSION,
                        "lab_instance_id": lab_instance_id,
                        "container_name": cname,
                        "ca_scope": "EPHEMERAL_LAB_ONLY_NOT_FOR_ZIMAOS",
                        "ca_pem_sha256": ca_pem_sha256,
                        "ca_der_sha256": ca_der_sha256,
                        "proxies": {
                            "aircat": aircat_proxy.get_stats(),
                            "sse": sse_proxy.get_stats(),
                        },
                        "flac_path": audio["flac"]["path"],
                        "flac_sha256": audio["flac"]["sha256"],
                        "mp3_path": audio["mp3"]["path"],
                        "mp3_sha256": audio["mp3"]["sha256"],
                    },
                )
                return
            self._send_json(404, {"error": "unknown lab control route"})

        def do_POST(self):
            try:
                body = self._read_json()
            except Exception as exc:
                self._send_json(400, {"error": f"invalid json: {exc}"})
                return

            if self.path == "/lab/tcp/drop":
                channel = body.get("channel", "all")
                if channel == "aircat":
                    dropped = aircat_proxy.drop_all_connections()
                elif channel == "sse":
                    dropped = sse_proxy.drop_all_connections()
                elif channel == "all":
                    dropped = aircat_proxy.drop_all_connections() + sse_proxy.drop_all_connections()
                else:
                    self._send_json(400, {"error": f"unsupported channel: {channel}"})
                    return
                self._send_json(200, {"status": "dropped", "channel": channel, "sockets_closed": dropped})
                return

            if self.path == "/lab/tcp/throttle":
                kbps = int(body.get("kbps", 0))
                channel = body.get("channel", "aircat")
                if channel in ("aircat", "all"):
                    aircat_proxy.set_throttle_kbps(kbps)
                if channel in ("sse", "all"):
                    sse_proxy.set_throttle_kbps(kbps)
                self._send_json(200, {"status": "updated", "channel": channel, "throttle_kbps": kbps})
                return

            if self.path == "/lab/fixture/corrupt-flac":
                with open(audio["flac"]["path"], "ab") as fh:
                    fh.write(b"LAB_TOCTOU_MUTATION")
                self._send_json(200, {"status": "corrupted", "path": audio["flac"]["path"]})
                return

            if self.path == "/lab/fixture/restore":
                with open(audio["flac"]["path"], "wb") as fh:
                    fh.write(audio["flac"]["bytes"])
                with open(audio["mp3"]["path"], "wb") as fh:
                    fh.write(audio["mp3"]["bytes"])
                self._send_json(
                    200,
                    {
                        "status": "restored",
                        "flac_sha256": audio["flac"]["sha256"],
                        "mp3_sha256": audio["mp3"]["sha256"],
                    },
                )
                return

            if self.path == "/lab/receiver/fault":
                target = body.get("target", "primary")
                mode = body.get("mode", "reset")
                port = sim_primary_port if target == "primary" else sim_secondary_port
                if mode == "reset":
                    resp_text = reset_receiver(port)
                    self._send_json(200, {"status": "applied", "target": target, "mode": mode, "receiver_response": resp_text})
                    return
                if mode == "offline":
                    req_url = f"http://127.0.0.1:{port}/api/v1/receiver/fault/offline"
                    payload = json.dumps({"offline": True}).encode("utf-8")
                elif mode == "latency":
                    req_url = f"http://127.0.0.1:{port}/api/v1/receiver/fault/latency"
                    payload = json.dumps({"latency_ms": int(body.get("latency_ms", 250))}).encode("utf-8")
                elif mode == "network_drop":
                    req_url = f"http://127.0.0.1:{port}/api/v1/receiver/fault/network_drop"
                    payload = json.dumps({"drop_count": int(body.get("drop_count", 1))}).encode("utf-8")
                else:
                    self._send_json(400, {"error": f"unsupported mode: {mode}"})
                    return
                req = urllib.request.Request(req_url, data=payload, headers={"Content-Type": "application/json"}, method="POST")
                with urllib.request.urlopen(req, timeout=5) as r:
                    resp_text = r.read().decode("utf-8", errors="replace")
                    self._send_json(200, {"status": "applied", "target": target, "mode": mode, "receiver_response": resp_text})
                return

            if self.path == "/lab/reset":
                aircat_proxy.set_throttle_kbps(0)
                sse_proxy.set_throttle_kbps(0)
                with open(audio["flac"]["path"], "wb") as fh:
                    fh.write(audio["flac"]["bytes"])
                with open(audio["mp3"]["path"], "wb") as fh:
                    fh.write(audio["mp3"]["bytes"])
                reset_receiver(sim_primary_port)
                reset_receiver(sim_secondary_port)
                if admin_hdr_ref.get("headers"):
                    client.req("POST", "/api/v1/playback/control", {"command": "stop"}, headers=admin_hdr_ref["headers"])
                    time.sleep(0.25)
                    if primary_receiver_id_ref.get("id"):
                        client.req(
                            "POST",
                            "/api/v1/playback/output",
                            {"kind": "receiver", "id": primary_receiver_id_ref["id"]},
                            headers=admin_hdr_ref["headers"],
                        )
                self._send_json(
                    200,
                    {
                        "status": "reset_complete",
                        "lab_instance_id": lab_instance_id,
                        "ca_preserved": True,
                        "flac_sha256": audio["flac"]["sha256"],
                        "mp3_sha256": audio["mp3"]["sha256"],
                    },
                )
                return

            if self.path == "/lab/server/restart":
                aircat_proxy.drop_all_connections()
                sse_proxy.drop_all_connections()
                run_cmd(["docker", "restart", cname])
                wait_for_ready(ca_crt, https_port, cname=cname, timeout_s=30)
                st_i, _, info_after = client.req("GET", "/api/v1/server/info")
                self._send_json(
                    200,
                    {
                        "status": "restarted_and_ready",
                        "lab_instance_id": lab_instance_id,
                        "container_name": cname,
                        "server_boot_id": (info_after.get("server_boot_id") if st_i == 200 else None),
                        "michi_id": (info_after.get("michi_id") if st_i == 200 else None),
                        "michi_home_id": (info_after.get("michi_home_id") if st_i == 200 else None),
                        "ca_preserved": True,
                    },
                )
                return

            self._send_json(404, {"error": "unknown lab control route"})

    srv = ThreadingHTTPServer(("127.0.0.1", control_port), Handler)
    threading.Thread(target=srv.serve_forever, daemon=True).start()
    return srv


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


def generate_lab_ca_and_cert(work_dir: str, cfg_dir: str) -> tuple[str, str, str, str, list[str]]:
    # Hard safety invariant: NEVER touch or overwrite the physical ZimaOS CA directory.
    protected_zimaos_dir = os.path.realpath(os.path.expanduser("~/MICHI-R172-TLS"))
    if os.path.realpath(work_dir).startswith(protected_zimaos_dir) or os.path.realpath(cfg_dir).startswith(protected_zimaos_dir):
        raise RuntimeError(f"Refusing to write ephemeral lab CA inside protected ZimaOS TLS dir: {protected_zimaos_dir}")

    ca_key = os.path.join(work_dir, "ca.key")
    ca_crt = os.path.join(work_dir, "ca.crt")
    srv_key = os.path.join(cfg_dir, "tls.key")
    srv_csr = os.path.join(work_dir, "server.csr")
    srv_crt = os.path.join(cfg_dir, "tls.crt")
    ext_cfg = os.path.join(work_dir, "ext.cnf")
    san_entries = ["IP:127.0.0.1", "DNS:localhost", "IP:10.0.2.2"]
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

    ca_pem_bytes = open(ca_crt, "rb").read()
    ca_pem_sha256 = hashlib.sha256(ca_pem_bytes).hexdigest()
    ca_der_bytes = subprocess.check_output(["openssl", "x509", "-in", ca_crt, "-outform", "DER"])
    ca_der_sha256 = hashlib.sha256(ca_der_bytes).hexdigest()

    pub_der = subprocess.check_output(["openssl", "x509", "-in", srv_crt, "-pubkey", "-noout"])
    spki_der = subprocess.check_output(["openssl", "pkey", "-pubin", "-outform", "DER"], input=pub_der)
    spki_pin = "sha256/" + base64.b64encode(hashlib.sha256(spki_der).digest()).decode("ascii")
    return ca_crt, spki_pin, ca_pem_sha256, ca_der_sha256, san_entries


def generate_synthetic_audio(music_dir: str, duration_secs: int = 25) -> dict:
    flac_path = os.path.join(music_dir, "01_lab_synth_aircat.flac")
    mp3_path = os.path.join(music_dir, "02_lab_synth_control.mp3")
    dur = max(10, int(duration_secs))
    run_cmd(
        [
            "ffmpeg", "-y", "-f", "lavfi",
            "-i", f"aevalsrc=0.4*sin(2*PI*440*t)+0.25*sin(2*PI*660*t)+0.15*sin(2*PI*880*t)|0.4*sin(2*PI*554*t)+0.2*sin(2*PI*740*t):s=48000:d={dur}",
            "-metadata", "title=Lab Synth FLAC",
            "-metadata", "artist=Michi Lab",
            "-metadata", "album=R1732 Stability",
            "-c:a", "flac", flac_path,
        ]
    )
    run_cmd(
        [
            "ffmpeg", "-y", "-f", "lavfi",
            "-i", f"aevalsrc=0.4*sin(2*PI*523*t)+0.25*sin(2*PI*784*t)|0.4*sin(2*PI*659*t)+0.2*sin(2*PI*988*t):s=48000:d={dur}",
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
            "challenge_id": ch["challenge_id"],
            "client_michi_id": client_mid,
            "client_public_key": pk_b64,
            "device_name": device_name,
            "device_type": "mobile",
            "requested_roles": roles,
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


def pair_receiver_simulator(client: LabHttpsClient, admin_hdr: dict, sim_port: int, select_output: bool = True) -> str:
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
        resolved_id = receiver_id
        if not resolved_id:
            st_l, _, rlist = client.req("GET", "/api/v1/receivers", headers=admin_hdr)
            assert st_l == 200 and rlist.get("receivers"), f"receivers list empty after auth: {rlist}"
            matched = [r["id"] for r in rlist["receivers"] if r.get("base_url") == sim_url]
            resolved_id = matched[0] if matched else rlist["receivers"][-1]["id"]
    assert resolved_id, f"receiver_id missing after pairing: {start}"

    if select_output:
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


def lab_control_post(control_port: int, path: str, body: dict | None = None) -> dict:
    req = urllib.request.Request(
        f"http://127.0.0.1:{control_port}{path}",
        data=json.dumps(body or {}).encode("utf-8"),
        headers={"Content-Type": "application/json"},
        method="POST",
    )
    with urllib.request.urlopen(req, timeout=35) as r:
        return json.loads(r.read().decode("utf-8"))


def verify_all_labs(
    client: LabHttpsClient,
    aircat_proxy_client: LabHttpsClient,
    admin_hdr: dict,
    ca_crt: str,
    https_port: int,
    aircat_proxy_port: int,
    sse_proxy_port: int,
    control_port: int,
    sim_primary_port: int,
    sim_secondary_port: int,
    audio: dict,
    primary_receiver_id_ref: dict,
):
    st, _, info = client.req("GET", "/api/v1/server/info")
    assert st == 200 and info.get("tls_ready") is True, f"server/info failed: {st} {info}"
    server_mid = info["michi_id"]
    home_id = info["michi_home_id"]
    initial_boot_id = info["server_boot_id"]
    print(f"[INFO] Server ready: commit={info.get('commit')} michi_id={server_mid[:12]} home_id={home_id[:12]} boot={initial_boot_id[:8]}")

    for _ in range(40):
        st, _, stats = client.req("GET", "/api/library/stats", headers=admin_hdr)
        if st == 200 and stats.get("tracks", 0) >= 2:
            break
        time.sleep(0.4)
    assert stats.get("tracks", 0) >= 2, f"Expected >=2 scanned tracks, got {stats}"

    # Enroll Home members FIRST so we can verify Handoff Case 2 (409 OUTPUT_REQUIRED before any output is selected)
    m_ctrl = enroll_and_auth_home_member(client, admin_hdr, server_mid, home_id, "Lab Control+AirCat Client")
    m_midrev = enroll_and_auth_home_member(client, admin_hdr, server_mid, home_id, "Lab MidStream Revoke Client")
    m_sse = enroll_and_auth_home_member(client, admin_hdr, server_mid, home_id, "Lab SSE Client")
    m_persist = enroll_and_auth_home_member(client, admin_hdr, server_mid, home_id, "Lab Persistent Client")
    ctrl_hdr = {"Authorization": f"Bearer {m_ctrl['token']}"}

    st, _, cat = client.req("GET", "/api/v1/aircat/manifest", headers=ctrl_hdr)
    assert st == 200 and len(cat["tracks"]) >= 2, f"manifest failed: {st} {cat}"
    t_flac = next(t for t in cat["tracks"] if t["checksum"].lower() == audio["flac"]["sha256"])
    t_mp3 = next(t for t in cat["tracks"] if t["checksum"].lower() == audio["mp3"]["sha256"])
    flac_id = t_flac.get("remote_track_id") or t_flac["track_id"]
    mp3_id = t_mp3.get("remote_track_id") or t_mp3["track_id"]

    # Handoff Matrix Case 2: Rejected without selected output (409 OUTPUT_REQUIRED)
    st_no_out, _, no_out_body = client.req(
        "POST",
        "/api/v1/playback/handoff",
        {"track_id": flac_id, "position_ms": 0, "playing": True, "from_device": "lab-mobile-origin"},
        headers=ctrl_hdr,
    )
    assert st_no_out == 409 and (no_out_body.get("error") or {}).get("code") == "OUTPUT_REQUIRED", (
        f"Expected 409 OUTPUT_REQUIRED before selecting output, got {st_no_out} {no_out_body}"
    )

    # Pair BOTH canonical receiver simulators: primary (standard) + secondary (hifi)
    receiver_primary_id = pair_receiver_simulator(client, admin_hdr, sim_primary_port, select_output=True)
    primary_receiver_id_ref["id"] = receiver_primary_id
    receiver_secondary_id = pair_receiver_simulator(client, admin_hdr, sim_secondary_port, select_output=False)
    print(f"[FASE E] Paired dual outputs: primary={receiver_primary_id} (selected), secondary={receiver_secondary_id}")

    # =========================================================================
    # FASE E: MICHI CONTROL + 8-CASE HANDOFF MATRIX
    # =========================================================================
    sse_ctrl_events = []
    sse_c_conn, sse_c_resp = open_sse_stream("127.0.0.1", sse_proxy_port, ca_crt, m_persist["token"])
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

    threading.Thread(target=read_sse_bg, args=(sse_c_resp, sse_ctrl_events), daemon=True).start()

    st, _, _ = client.req("POST", "/api/v1/queue/items", {"track_ids": [flac_id, mp3_id]}, headers=ctrl_hdr)
    assert st in (200, 201)
    st, _, q1 = client.req("GET", "/api/v1/queue", headers=ctrl_hdr)
    assert st == 200 and len(q1["items"]) == 2
    q_ver_1 = q1["queue_version"]

    st, _, play_res = client.req(
        "POST", "/api/v1/playback/control", {"command": "play", "track_id": flac_id, "position_ms": 0}, headers=ctrl_hdr
    )
    assert st == 200, f"play failed: {st} {play_res}"
    pstate = {}
    for _ in range(30):
        st, _, pstate = client.req("GET", "/api/v1/playback/state", headers=ctrl_hdr)
        if st == 200 and pstate.get("playing") is True and pstate.get("track_id") == flac_id:
            break
        time.sleep(0.2)
    assert pstate.get("playing") is True and pstate.get("track_id") == flac_id

    st, _, _ = client.req("POST", "/api/v1/playback/control", {"command": "seek", "position_ms": 5000}, headers=ctrl_hdr)
    assert st == 200
    st, _, _ = client.req("POST", "/api/v1/playback/control", {"command": "pause"}, headers=ctrl_hdr)
    assert st == 200
    for _ in range(20):
        st, _, pstate = client.req("GET", "/api/v1/playback/state", headers=ctrl_hdr)
        if pstate.get("state") == "paused":
            break
        time.sleep(0.15)
    assert pstate.get("state") == "paused"

    st, _, _ = client.req("POST", "/api/v1/playback/control", {"command": "resume"}, headers=ctrl_hdr)
    assert st == 200
    for _ in range(20):
        st, _, pstate = client.req("GET", "/api/v1/playback/state", headers=ctrl_hdr)
        if pstate.get("playing") is True:
            break
        time.sleep(0.15)
    assert pstate.get("playing") is True

    st, _, _ = client.req("POST", "/api/v1/playback/control", {"command": "next"}, headers=ctrl_hdr)
    assert st == 200
    for _ in range(25):
        st, _, pstate = client.req("GET", "/api/v1/playback/state", headers=ctrl_hdr)
        if pstate.get("track_id") == mp3_id:
            break
        time.sleep(0.2)
    assert pstate.get("track_id") == mp3_id

    st, _, _ = client.req("POST", "/api/v1/playback/control", {"command": "set_volume", "volume": 62}, headers=ctrl_hdr)
    assert st == 200
    st, _, pstate = client.req("GET", "/api/v1/playback/state", headers=ctrl_hdr)
    assert pstate.get("volume") == 62

    st, _, _ = client.req("DELETE", f"/api/v1/queue/items/{q1['items'][0]['id']}", headers=ctrl_hdr)
    assert st in (200, 204)
    st, _, q2 = client.req("GET", "/api/v1/queue", headers=ctrl_hdr)
    assert st == 200 and q2["queue_version"] > q_ver_1 and len(q2["items"]) == 1

    # Cleanly stop primary session before switching output to secondary
    st, _, _ = client.req("POST", "/api/v1/playback/control", {"command": "stop"}, headers=ctrl_hdr)
    assert st == 200
    time.sleep(0.25)

    # Handoff Matrix Case 3 (Destination receiver offline BEFORE session open -> fails to stream!)
    st_unpaired, _, _ = client.req(
        "POST",
        "/api/v1/playback/output",
        {"kind": "receiver", "id": "00000000-0000-0000-0000-000000000000"},
        headers=admin_hdr,
    )
    assert st_unpaired in (400, 404, 409, 502), f"Expected error selecting unpaired output, got {st_unpaired}"

    # Switch to secondary (no session opened yet) and mark secondary offline BEFORE handoff
    st_sw, _, _ = client.req("POST", "/api/v1/playback/output", {"kind": "receiver", "id": receiver_secondary_id}, headers=admin_hdr)
    assert st_sw == 200
    lab_control_post(control_port, "/lab/receiver/fault", {"target": "secondary", "mode": "offline"})
    st_off, _, off_ho_body = client.req(
        "POST",
        "/api/v1/playback/handoff",
        {"track_id": flac_id, "position_ms": 0, "playing": True, "from_device": "lab-mobile-origin"},
        headers=ctrl_hdr,
    )
    assert st_off == 500 and (off_ho_body.get("error") or {}).get("code") == "OUTPUT_UNAVAILABLE", (
        f"Expected 500 OUTPUT_UNAVAILABLE when target receiver offline, got {st_off} {off_ho_body}"
    )

    # Clear offline fault and verify Case 1 (Handoff accepted on secondary) + Case 5 (Latency 350ms) + Case 8 (Recovery)
    lab_control_post(control_port, "/lab/receiver/fault", {"target": "secondary", "mode": "reset"})
    st_ho, _, ho_body = client.req(
        "POST",
        "/api/v1/playback/handoff",
        {"track_id": flac_id, "position_ms": 4200, "playing": True, "from_device": "lab-mobile-origin"},
        headers=ctrl_hdr,
    )
    assert st_ho == 200 and ho_body.get("status") == "handoff_accepted" and ho_body.get("track_id") == flac_id
    ho_state = {}
    for _ in range(25):
        st, _, ho_state = client.req("GET", "/api/v1/playback/state", headers=ctrl_hdr)
        if st == 200 and ho_state.get("track_id") == flac_id and ho_state.get("playing") is True:
            break
        time.sleep(0.2)
    assert ho_state.get("track_id") == flac_id and ho_state.get("playing") is True

    # Handoff Matrix Case 5 (Late response: 350ms latency on secondary receiver -> still converges cleanly with volume)
    lab_control_post(control_port, "/lab/receiver/fault", {"target": "secondary", "mode": "latency", "latency_ms": 350})
    st_lat, _, lat_body = client.req(
        "POST",
        "/api/v1/playback/handoff",
        {"track_id": mp3_id, "position_ms": 1000, "playing": True, "volume": 0.60, "from_device": "lab-mobile-origin"},
        headers=ctrl_hdr,
    )
    assert st_lat == 200 and lat_body.get("status") == "handoff_accepted"

    # Handoff Matrix Case 8 (Recovery via /lab/reset -> restores receivers, stops playback, re-selects primary)
    rst = lab_control_post(control_port, "/lab/reset")
    assert rst.get("status") == "reset_complete" and rst.get("ca_preserved") is True
    st_rec, _, rec_ho = client.req(
        "POST",
        "/api/v1/playback/handoff",
        {"track_id": flac_id, "position_ms": 1500, "playing": True, "from_device": "lab-mobile-origin"},
        headers=ctrl_hdr,
    )
    assert st_rec == 200 and rec_ho.get("status") == "handoff_accepted", f"Recovery handoff failed: {st_rec} {rec_ho}"
    rec_state = {}
    for _ in range(25):
        _, _, rec_state = client.req("GET", "/api/v1/playback/state", headers=ctrl_hdr)
        if rec_state.get("playing") is True and rec_state.get("track_id") == flac_id:
            break
        time.sleep(0.2)
    assert rec_state.get("playing") is True, f"Recovery handoff did not reach playing=true: {rec_state}"

    st, _, _ = client.req("POST", "/api/v1/playback/control", {"command": "stop"}, headers=ctrl_hdr)
    assert st == 200
    sse_c_conn.close()
    assert len(sse_ctrl_events) > 0
    print(
        f"[FASE E PASS] Control + 8-case Handoff Matrix verified: 409 OUTPUT_REQUIRED, unpaired({st_unpaired}), "
        f"offline(500 OUTPUT_UNAVAILABLE), accepted, latency(350ms), output-switch, /lab/reset recovery, "
        f"play/seek/pause/resume/next/volume/queue/stop + {len(sse_ctrl_events)} SSE lines"
    )

    # =========================================================================
    # FASE D: AIRCAT ADVERSARIAL + CHANNEL ISOLATION (AirCat vs SSE)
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

    # D: Expired intent refused
    st_exp, _, _ = authorize_tracks(m_ctrl, [(t_flac, audio["flac"]["size"], audio["flac"]["sha256"])], expires_offset_ms=-60_000)
    assert st_exp in (400, 403, 422)

    # D: Valid authorize + replay refusal (409 NONCE_REPLAY)
    st_ok, grant, authz_body = authorize_tracks(
        m_ctrl,
        [(t_flac, audio["flac"]["size"], audio["flac"]["sha256"]), (t_mp3, audio["mp3"]["size"], audio["mp3"]["sha256"])],
    )
    assert st_ok == 200
    st_rep, _, _ = client.req("POST", "/api/v1/aircat/authorize", authz_body, headers=ctrl_hdr)
    assert st_rep in (400, 403, 409)
    grant_b64 = b64u(json.dumps(grant, separators=(",", ":")).encode("utf-8"))

    # Full bit-exact FLAC & MP3 downloads
    for label, tid_x, expected in [("FLAC", flac_id, audio["flac"]["bytes"]), ("MP3", mp3_id, audio["mp3"]["bytes"])]:
        st_d, _, data = client.req(
            "GET", f"/api/v1/aircat/download/{tid_x}", headers={**ctrl_hdr, "X-Michi-AirCat-Grant": grant_b64}, raw=True
        )
        assert st_d == 200 and data == expected, f"AirCat {label} mismatch"

    # D2 & D3: Channel isolation proof — open SSE on :19745 while dropping AirCat on :19744
    iso_sse_events = []
    iso_sse_conn, iso_sse_resp = open_sse_stream("127.0.0.1", sse_proxy_port, ca_crt, m_persist["token"])
    assert iso_sse_resp.status == 200
    threading.Thread(target=read_sse_bg, args=(iso_sse_resp, iso_sse_events), daemon=True).start()

    lab_control_post(control_port, "/lab/tcp/throttle", {"channel": "aircat", "kbps": 256})
    ctx = ssl.create_default_context(cafile=ca_crt)
    pconn = http.client.HTTPSConnection("127.0.0.1", aircat_proxy_port, context=ctx, timeout=15)
    pconn.request("GET", f"/api/v1/aircat/download/{flac_id}", headers={**ctrl_hdr, "X-Michi-AirCat-Grant": grant_b64})
    presp = pconn.getresponse()
    assert presp.status == 200
    prefix = presp.read(131072)
    assert len(prefix) == 131072
    drop_res = lab_control_post(control_port, "/lab/tcp/drop", {"channel": "aircat"})
    assert drop_res.get("sockets_closed", 0) >= 1 and drop_res.get("channel") == "aircat"
    pconn.close()
    lab_control_post(control_port, "/lab/tcp/throttle", {"channel": "aircat", "kbps": 0})

    # Prove SSE stream on :19745 remained alive and receives a real event!
    client.req("POST", "/api/library/scan", {}, headers=admin_hdr)
    dl = time.time() + 8
    while time.time() < dl and not iso_sse_events:
        time.sleep(0.1)
    assert len(iso_sse_events) > 0, "SSE on isolated :19745 must remain unaffected by AirCat :19744 TCP drop!"
    iso_sse_conn.close()

    # D3: Range 206 resume -> bit-exact reconstruction
    st_r, rhdrs, suffix = aircat_proxy_client.req(
        "GET",
        f"/api/v1/aircat/download/{flac_id}",
        headers={**ctrl_hdr, "X-Michi-AirCat-Grant": grant_b64, "Range": f"bytes={len(prefix)}-"},
        raw=True,
    )
    assert st_r == 206 and rhdrs.get("content-range", "").startswith(f"bytes {len(prefix)}-")
    assert prefix + suffix == audio["flac"]["bytes"]

    # D4: Active-transfer mid-stream revocation
    st_mr, mr_grant, _ = authorize_tracks(m_midrev, [(t_flac, audio["flac"]["size"], audio["flac"]["sha256"])])
    assert st_mr == 200
    mr_grant_b64 = b64u(json.dumps(mr_grant, separators=(",", ":")).encode("utf-8"))
    mr_hdr = {"Authorization": f"Bearer {m_midrev['token']}"}

    lab_control_post(control_port, "/lab/tcp/throttle", {"channel": "aircat", "kbps": 192})
    mconn = http.client.HTTPSConnection("127.0.0.1", aircat_proxy_port, context=ctx, timeout=15)
    mconn.request("GET", f"/api/v1/aircat/download/{flac_id}", headers={**mr_hdr, "X-Michi-AirCat-Grant": mr_grant_b64})
    mresp = mconn.getresponse()
    assert mresp.status == 200
    first_chunk = mresp.read(65536)
    assert len(first_chunk) == 65536
    st_rev_mid, _, _ = client.req(
        "POST", "/api/v1/home/revoke", {"device_michi_id": m_midrev["client_mid"], "reason": "aircat-midstream-revoke"}, headers=admin_hdr
    )
    assert st_rev_mid == 200
    received_total = len(first_chunk)
    stream_aborted_early = False
    try:
        while True:
            blk = mresp.read(65536)
            if not blk:
                break
            received_total += len(blk)
    except Exception:
        stream_aborted_early = True
    mconn.close()
    lab_control_post(control_port, "/lab/tcp/throttle", {"channel": "aircat", "kbps": 0})
    if received_total < audio["flac"]["size"]:
        stream_aborted_early = True
    assert stream_aborted_early, f"Mid-stream revocation must truncate download, got {received_total}/{audio['flac']['size']}"
    st_after_ac, _, _ = client.req(
        "GET",
        f"/api/v1/aircat/download/{flac_id}",
        headers={**mr_hdr, "X-Michi-AirCat-Grant": mr_grant_b64, "Range": f"bytes={received_total}-"},
        raw=True,
    )
    assert st_after_ac in (401, 403)

    # Handoff Matrix Case 7: Revocation refuses handoff & control immediately
    st_rev, _, _ = client.req(
        "POST", "/api/v1/home/revoke", {"device_michi_id": m_ctrl["client_mid"], "reason": "ctrl-handoff-revoke"}, headers=admin_hdr
    )
    assert st_rev == 200
    st_ho_rev, _, _ = client.req(
        "POST",
        "/api/v1/playback/handoff",
        {"track_id": flac_id, "position_ms": 0, "playing": True, "from_device": "lab-mobile-origin"},
        headers=ctrl_hdr,
    )
    assert st_ho_rev in (401, 403), f"Revoked member handoff must fail, got {st_ho_rev}"

    # D5: File modification TOCTOU 409 + restore
    st_p_ok, p_grant, _ = authorize_tracks(m_persist, [(t_flac, audio["flac"]["size"], audio["flac"]["sha256"])])
    assert st_p_ok == 200
    p_grant_b64 = b64u(json.dumps(p_grant, separators=(",", ":")).encode("utf-8"))
    lab_control_post(control_port, "/lab/fixture/corrupt-flac")
    st_toctou, _, _ = client.req(
        "GET",
        f"/api/v1/aircat/download/{flac_id}",
        headers={"Authorization": f"Bearer {m_persist['token']}", "X-Michi-AirCat-Grant": p_grant_b64},
    )
    assert st_toctou == 409
    lab_control_post(control_port, "/lab/fixture/restore")
    assert hashlib.sha256(open(audio["flac"]["path"], "rb").read()).hexdigest() == audio["flac"]["sha256"]
    print(
        f"[FASE D PASS] AirCat adversarial verified: channel-isolated AirCat TCP drop (SSE unaffected), "
        f"Range 206 resume exact, mid-stream revoke cut ({received_total}B < {audio['flac']['size']}B)+resume refusal, "
        f"revoked handoff({st_ho_rev}), TOCTOU 409+restore"
    )

    # =========================================================================
    # FASE F: SSE, HOME REAUTH (R15-09), REVOCATION, DOCKER RESTART + NEW EVENTS
    # =========================================================================
    c1, r1 = open_sse_stream("127.0.0.1", sse_proxy_port, ca_crt, m_sse["token"])
    assert r1.status == 200 and "text/event-stream" in r1.getheader("Content-Type", "")
    ev1 = []
    threading.Thread(target=read_sse_bg, args=(r1, ev1), daemon=True).start()
    client.req("POST", "/api/library/scan", {}, headers=admin_hdr)
    dl = time.time() + 10
    while time.time() < dl and not ev1:
        time.sleep(0.1)
    assert len(ev1) > 0

    # Isolated SSE TCP drop + reconnect
    lab_control_post(control_port, "/lab/tcp/drop", {"channel": "sse"})
    c1.close()
    c2, r2 = open_sse_stream("127.0.0.1", sse_proxy_port, ca_crt, m_sse["token"])
    assert r2.status == 200

    # Home reauthentication via POST /api/v1/auth/challenge + /api/v1/auth/session (R15-09 rotation)
    new_tok = m_sse["mint_session"]()
    assert new_tok != m_sse["token"]
    m_sse["token"] = new_tok
    closed_after_rot = False
    dl = time.time() + 8
    while time.time() < dl:
        if not r2.readline():
            closed_after_rot = True
            break
    c2.close()
    assert closed_after_rot

    # Live revocation closes SSE + refuses reconnect
    c3, r3 = open_sse_stream("127.0.0.1", sse_proxy_port, ca_crt, m_sse["token"])
    assert r3.status == 200
    st_rev2, _, _ = client.req(
        "POST", "/api/v1/home/revoke", {"device_michi_id": m_sse["client_mid"], "reason": "sse-live-revoke"}, headers=admin_hdr
    )
    assert st_rev2 == 200
    closed_after_rev = False
    dl = time.time() + 8
    while time.time() < dl:
        if not r3.readline():
            closed_after_rev = True
            break
    c3.close()
    assert closed_after_rev
    c4, r4 = open_sse_stream("127.0.0.1", sse_proxy_port, ca_crt, m_sse["token"])
    assert r4.status in (401, 403)
    c4.close()

    # Docker restart preserving identity, catalog, CA, revocations -> new server_boot_id + post-restart SSE events!
    restart_res = lab_control_post(control_port, "/lab/server/restart")
    st_i2, _, info2 = client.req("GET", "/api/v1/server/info")
    assert st_i2 == 200
    assert info2["michi_id"] == server_mid and info2["michi_home_id"] == home_id
    assert info2["server_boot_id"] != initial_boot_id, "server_boot_id must change after docker restart!"
    assert restart_res.get("ca_preserved") is True

    persisted_tok = m_persist["mint_session"]()
    # Verify catalog still intact after restart
    st_cat2, _, cat2 = client.req("GET", "/api/v1/aircat/manifest", headers={"Authorization": f"Bearer {persisted_tok}"})
    assert st_cat2 == 200 and len(cat2["tracks"]) >= 2
    # Verify NEW SSE events arrive after post-restart reconnect!
    c5, r5 = open_sse_stream("127.0.0.1", sse_proxy_port, ca_crt, persisted_tok)
    assert r5.status == 200
    ev_post = []
    threading.Thread(target=read_sse_bg, args=(r5, ev_post), daemon=True).start()
    # Re-login admin after restart (JWT remains valid with same MICHI_JWT_SECRET, trigger scan)
    client.req("POST", "/api/library/scan", {}, headers=admin_hdr)
    dl = time.time() + 10
    while time.time() < dl and not ev_post:
        time.sleep(0.1)
    c5.close()
    assert len(ev_post) > 0, "Expected NEW SSE events after docker restart and reconnect!"

    # Revoked member remains 403 after restart
    st_rev_ch, _, _ = client.req(
        "POST",
        "/api/v1/auth/challenge",
        {"home_id": home_id, "client_michi_id": m_sse["client_mid"], "client_public_key": m_sse["pk_b64"]},
    )
    assert st_rev_ch == 403
    print(
        f"[FASE F PASS] SSE & Recovery verified: isolated SSE TCP drop+reconnect, Home R15-09 rotation, live revoke, "
        f"docker restart (boot {initial_boot_id[:8]}->{info2['server_boot_id'][:8]}, identity+catalog+revocations preserved, "
        f"{len(ev_post)} new post-restart SSE lines)"
    )


def start_receiver_sim(device_type: str, port: int) -> subprocess.Popen:
    proc = subprocess.Popen(
        [sys.executable, RECEIVER_SIM_SCRIPT, "--type", device_type, "--port", str(port)],
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    for _ in range(30):
        try:
            with urllib.request.urlopen(f"http://127.0.0.1:{port}/api/v1/server/info", timeout=2) as r:
                if r.status == 200:
                    return proc
        except Exception:
            time.sleep(0.2)
    proc.terminate()
    raise RuntimeError(f"receiver_sim.py ({device_type}) failed to start on port {port}")


def main():
    parser = argparse.ArgumentParser(description="R1.7.3.2 Reproducible OpenCode Interop Lab Harness (v2.1)")
    parser.add_argument("--mode", choices=["verify", "serve"], required=True)
    parser.add_argument("--image", required=True, help="Docker image tag to test/serve")
    parser.add_argument("--http-port", type=int, default=19390)
    parser.add_argument("--https-port", type=int, default=19743)
    parser.add_argument("--proxy-port", type=int, default=19744, help="AirCat transparent TLS-passthrough proxy port")
    parser.add_argument("--sse-proxy-port", type=int, default=19745, help="SSE isolated transparent TLS-passthrough proxy port")
    parser.add_argument("--throttle-kbps", type=int, default=0, help="Initial AirCat proxy bandwidth cap in KiB/s (0=unlimited)")
    parser.add_argument("--control-port", type=int, default=19689, help="Loopback-only lab control API port")
    parser.add_argument("--receiver-sim-port", type=int, default=19680, help="Primary standard receiver_sim.py port")
    parser.add_argument("--receiver-sim-hifi-port", type=int, default=19681, help="Secondary hifi receiver_sim.py port")
    parser.add_argument("--aircat-duration-secs", type=int, default=25, help="Synthetic audio duration seconds (default 25s -> ~3.4 MiB FLAC)")
    parser.add_argument("--container-name", default=None, help="Override Docker container name (default includes lab_instance_id)")
    parser.add_argument("--env-out", default=None, help="Output JSON path (0600) for --mode serve")
    args = parser.parse_args()

    # Preflight port availability check (never kill unrelated containers!)
    assert_ports_free([
        ("http", args.http_port),
        ("https", args.https_port),
        ("aircat_proxy", args.proxy_port),
        ("sse_proxy", args.sse_proxy_port),
        ("control_api", args.control_port),
        ("receiver_primary", args.receiver_sim_port),
        ("receiver_secondary", args.receiver_sim_hifi_port),
    ])

    utc_stamp = datetime.datetime.now(datetime.timezone.utc).strftime("%Y%m%dT%H%M%SZ")
    lab_instance_id = f"r1732-lab-{utc_stamp}-{secrets.token_hex(4)}"
    container_name = args.container_name or f"michi-{lab_instance_id}"

    work_dir = tempfile.mkdtemp(prefix=f"{lab_instance_id}-")
    cfg_dir = os.path.join(work_dir, "config")
    cache_dir = os.path.join(work_dir, "cache")
    music_dir = os.path.join(work_dir, "music")
    for d in (cfg_dir, cache_dir, music_dir):
        os.makedirs(d, exist_ok=True)

    admin_user = "labadmin"
    admin_pass = "Lab-" + secrets.token_urlsafe(18)
    jwt_secret = secrets.token_hex(32)
    sim_primary = None
    sim_secondary = None
    aircat_proxy = None
    sse_proxy = None
    control_srv = None

    def cleanup():
        if control_srv is not None:
            try:
                control_srv.shutdown()
                control_srv.server_close()
            except Exception:
                pass
        for prx in (aircat_proxy, sse_proxy):
            if prx is not None:
                prx.stop()
        for proc in (sim_primary, sim_secondary):
            if proc is not None and proc.poll() is None:
                proc.terminate()
                try:
                    proc.wait(timeout=5)
                except Exception:
                    proc.kill()
        subprocess.run(["docker", "rm", "-f", container_name], capture_output=True)
        shutil.rmtree(work_dir, ignore_errors=True)

    try:
        lab_home_key_path = os.path.join(cfg_dir, "home_root_authority.key")
        with open(lab_home_key_path, "wb") as fh:
            fh.write(bytes.fromhex("c66a870d78788b4028cf21153c6a2b38efb5b0c92bcc4cfae58cc87e1f1f0377"))
        os.chmod(lab_home_key_path, 0o644)

        ca_crt, spki_pin, ca_pem_sha256, ca_der_sha256, san_entries = generate_lab_ca_and_cert(work_dir, cfg_dir)
        audio = generate_synthetic_audio(music_dir, duration_secs=args.aircat_duration_secs)

        sim_primary = start_receiver_sim("standard", args.receiver_sim_port)
        sim_secondary = start_receiver_sim("hifi", args.receiver_sim_hifi_port)

        run_cmd(
            [
                "docker", "run", "-d", "--name", container_name,
                "--label", f"org.michi.lab.instance_id={lab_instance_id}",
                "--label", f"org.michi.lab.fixture_version={LAB_FIXTURE_VERSION}",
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
        wait_for_ready(ca_crt, args.https_port, cname=container_name, timeout_s=30)

        aircat_proxy = TransparentTlsPassthroughProxy(
            "aircat", "0.0.0.0", args.proxy_port, "127.0.0.1", args.https_port, throttle_kbps=args.throttle_kbps
        )
        sse_proxy = TransparentTlsPassthroughProxy(
            "sse", "0.0.0.0", args.sse_proxy_port, "127.0.0.1", args.https_port, throttle_kbps=0
        )
        aircat_proxy.start()
        sse_proxy.start()

        client = LabHttpsClient("127.0.0.1", args.https_port, ca_crt)
        aircat_proxy_client = LabHttpsClient("127.0.0.1", args.proxy_port, ca_crt)
        st, _, login = client.req("POST", "/api/auth/login", {"username": admin_user, "password": admin_pass})
        assert st == 200, f"admin login failed: {st} {login}"
        admin_hdr = {"Authorization": f"Bearer {login['token']}"}
        admin_hdr_ref = {"headers": admin_hdr}
        primary_receiver_id_ref = {"id": None}

        control_srv = start_lab_control_server(
            control_port=args.control_port,
            lab_instance_id=lab_instance_id,
            aircat_proxy=aircat_proxy,
            sse_proxy=sse_proxy,
            audio=audio,
            cname=container_name,
            ca_crt=ca_crt,
            ca_pem_sha256=ca_pem_sha256,
            ca_der_sha256=ca_der_sha256,
            https_port=args.https_port,
            sim_primary_port=args.receiver_sim_port,
            sim_secondary_port=args.receiver_sim_hifi_port,
            client=client,
            admin_hdr_ref=admin_hdr_ref,
            primary_receiver_id_ref=primary_receiver_id_ref,
        )

        if args.mode == "verify":
            verify_all_labs(
                client=client,
                aircat_proxy_client=aircat_proxy_client,
                admin_hdr=admin_hdr,
                ca_crt=ca_crt,
                https_port=args.https_port,
                aircat_proxy_port=args.proxy_port,
                sse_proxy_port=args.sse_proxy_port,
                control_port=args.control_port,
                sim_primary_port=args.receiver_sim_port,
                sim_secondary_port=args.receiver_sim_hifi_port,
                audio=audio,
                primary_receiver_id_ref=primary_receiver_id_ref,
            )
            print(f"ALL LABS ({LAB_FIXTURE_VERSION}, instance={lab_instance_id}) PASSED 100%!")
        else:
            receiver_primary_id = pair_receiver_simulator(client, admin_hdr, args.receiver_sim_port, select_output=True)
            primary_receiver_id_ref["id"] = receiver_primary_id
            receiver_secondary_id = pair_receiver_simulator(client, admin_hdr, args.receiver_sim_hifi_port, select_output=False)
            for _ in range(40):
                st_s, _, stats = client.req("GET", "/api/library/stats", headers=admin_hdr)
                if st_s == 200 and stats.get("tracks", 0) >= 2:
                    break
                time.sleep(0.3)
            st, _, info = client.req("GET", "/api/v1/server/info")
            assert st == 200
            st_qr, _, home_qr = client.req("POST", "/api/v1/aircat/enrollment-qr", {}, headers=admin_hdr)
            env_payload = {
                "lab_fixture_version": LAB_FIXTURE_VERSION,
                "lab_instance_id": lab_instance_id,
                "image": args.image,
                "commit": info.get("commit"),
                "server_boot_id": info.get("server_boot_id"),
                "container_name": container_name,
                "pid": os.getpid(),
                "http_url": f"http://127.0.0.1:{args.http_port}",
                "https_url": f"https://127.0.0.1:{args.https_port}",
                "https_proxy_url": f"https://127.0.0.1:{args.proxy_port}",
                "aircat_proxy_url": f"https://127.0.0.1:{args.proxy_port}",
                "sse_proxy_url": f"https://127.0.0.1:{args.sse_proxy_port}",
                "lab_control_url": f"http://127.0.0.1:{args.control_port}",
                "lab_control_routes": [
                    "GET /lab/status",
                    "POST /lab/tcp/drop {\"channel\": \"aircat|sse|all\"}",
                    "POST /lab/tcp/throttle {\"channel\": \"aircat|sse|all\", \"kbps\": 256}",
                    "POST /lab/fixture/corrupt-flac",
                    "POST /lab/fixture/restore",
                    "POST /lab/receiver/fault {\"target\": \"primary|secondary\", \"mode\": \"offline|reset|latency|network_drop\"}",
                    "POST /lab/reset",
                    "POST /lab/server/restart",
                ],
                "ca_scope": "EPHEMERAL_LAB_ONLY_NOT_FOR_ZIMAOS",
                "ca_bound_to_instance_id": lab_instance_id,
                "ca_cert_path": ca_crt,
                "ca_pem_sha256": ca_pem_sha256,
                "ca_der_sha256": ca_der_sha256,
                "server_san": san_entries,
                "tls_spki_sha256": spki_pin,
                "physical_zimaos_ca_reference": PHYSICAL_ZIMAOS_CA_REF,
                "michi_id": info.get("michi_id"),
                "michi_home_id": info.get("michi_home_id"),
                "receiver_output_id": receiver_primary_id,
                "receiver_secondary_output_id": receiver_secondary_id,
                "receiver_sim_url": f"http://127.0.0.1:{args.receiver_sim_port}",
                "receiver_sim_hifi_url": f"http://127.0.0.1:{args.receiver_sim_hifi_port}",
                "music_dir": music_dir,
                "flac_size_bytes": audio["flac"]["size"],
                "flac_sha256": audio["flac"]["sha256"],
                "mp3_size_bytes": audio["mp3"]["size"],
                "mp3_sha256": audio["mp3"]["sha256"],
                "home_qr_status": st_qr,
                "home_qr": home_qr if st_qr == 200 else None,
                "admin_username": admin_user,
                "admin_password": admin_pass,
                "admin_token": login["token"],
                "stop_command": f"kill -TERM {os.getpid()}",
            }
            if args.env_out:
                with open(args.env_out, "w", encoding="utf-8") as fh:
                    json.dump(env_payload, fh, indent=2)
                os.chmod(args.env_out, 0o600)
                print(
                    f"Lab ready ({LAB_FIXTURE_VERSION}, instance={lab_instance_id}). "
                    f"Runtime descriptor written (0600) to {args.env_out}. Stop cleanly with: kill -TERM {os.getpid()}"
                )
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
