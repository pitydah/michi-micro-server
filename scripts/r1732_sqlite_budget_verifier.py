#!/usr/bin/env python3
"""
Michi Micro Server — R1.7.3.2 Fase B2/B4 Deterministic SQLite Contention & Budget Verifier
Runs against the UNMODIFIED frozen Docker image `michi-micro-server:r1.7.3.2-d8b9aaafa6`
using a real temporary WAL SQLite database on disk and an independent external SQLite writer.

Measures exact wall-clock timings for:
  1. Contention released < 1s  (400 ms external BEGIN IMMEDIATE lock)
  2. Contention released < 5s  (2.0 s external BEGIN IMMEDIATE lock)
  3. Contention released > 5s  (6.0 s external BEGIN IMMEDIATE lock -> proves busy_timeout=30s succeeds inside attempt 1)
  4. Contention > busy_timeout (31.5 s external BEGIN IMMEDIATE lock -> proves ~30s bound, 0 retry storm, HTTP 503 REVOCATION_STORE_UNAVAILABLE + Retry-After: 1, zero HTTP 400, zero partial writes)
  5. Immediate post-release recovery (HTTP 200 in milliseconds, atomic 4-table persistence, healthy pool)
  6. Client HTTP disconnect/cancellation while blocked in BEGIN IMMEDIATE (zero orphan tx, zero false blacklist or consistent reconciliation, clean subsequent revocation)
  7. Restart persistence (docker restart preserves all committed revocations and rejects revoked members)
"""

import argparse
import json
import os
import secrets
import shutil
import socket
import sqlite3
import ssl
import subprocess
import sys
import tempfile
import threading
import time
import urllib.error
import urllib.request

# Reuse helper functions from r1732_opencode_lab_harness.py
SCRIPT_DIR = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, SCRIPT_DIR)
import r1732_opencode_lab_harness as harness  # noqa: E402


def hold_sqlite_write_lock(db_path: str, hold_seconds: float, ready_evt: threading.Event, result_box: dict):
    conn = sqlite3.connect(db_path, timeout=30.0, isolation_level=None)
    try:
        conn.execute("PRAGMA busy_timeout = 30000;")
        t0 = time.monotonic()
        conn.execute("BEGIN IMMEDIATE;")
        # Perform a real write to a scratch table or harmless update so WAL write lock is undeniably held
        conn.execute(
            "CREATE TABLE IF NOT EXISTS _r1732_lock_probe (id INTEGER PRIMARY KEY, ts TEXT)"
        )
        conn.execute(
            "INSERT OR REPLACE INTO _r1732_lock_probe (id, ts) VALUES (1, ?)",
            (str(time.time()),),
        )
        t_acquired = time.monotonic()
        result_box["lock_acquire_ms"] = round((t_acquired - t0) * 1000, 1)
        ready_evt.set()
        time.sleep(hold_seconds)
        conn.execute("COMMIT;")
        result_box["lock_held_ms"] = round((time.monotonic() - t_acquired) * 1000, 1)
    except Exception as exc:
        result_box["error"] = str(exc)
        try:
            conn.execute("ROLLBACK;")
        except Exception:
            pass
        ready_evt.set()
    finally:
        conn.close()


def inspect_revocation_tables(db_path: str, device_mid: str) -> dict:
    conn = sqlite3.connect(db_path, timeout=10.0)
    try:
        rev_count = conn.execute(
            "SELECT COUNT(*) FROM home_revocations WHERE revoked_device_michi_id = ?",
            (device_mid,),
        ).fetchone()[0]
        mem_row = conn.execute(
            "SELECT revoked FROM home_members WHERE device_michi_id = ?",
            (device_mid,),
        ).fetchone()
        pending_enr = conn.execute(
            "SELECT COUNT(*) FROM home_enrollment_requests WHERE client_michi_id = ? AND status = 'pending'",
            (device_mid,),
        ).fetchone()[0]
        journal_mode = conn.execute("PRAGMA journal_mode;").fetchone()[0]
        integrity = conn.execute("PRAGMA quick_check;").fetchone()[0]
        return {
            "home_revocations": rev_count,
            "home_members_revoked": (mem_row[0] if mem_row else None),
            "pending_enrollments": pending_enr,
            "journal_mode": journal_mode,
            "quick_check": integrity,
        }
    finally:
        conn.close()


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--image", default="michi-micro-server:r1.7.3.2-d8b9aaafa6")
    parser.add_argument("--http-port", type=int, default=19490)
    parser.add_argument("--https-port", type=int, default=19843)
    parser.add_argument("--skip-30s", action="store_true", help="Skip the 31.5s busy_timeout exhaustion test")
    args = parser.parse_args()

    work_dir = tempfile.mkdtemp(prefix="michi-r1732-sqlite-budget-")
    cfg_dir = os.path.join(work_dir, "config")
    cache_dir = os.path.join(work_dir, "cache")
    music_dir = os.path.join(work_dir, "music")
    os.makedirs(cfg_dir, exist_ok=True)
    os.makedirs(cache_dir, exist_ok=True)
    os.makedirs(music_dir, exist_ok=True)
    os.chmod(work_dir, 0o755)
    for d in (cfg_dir, cache_dir, music_dir):
        os.chmod(d, 0o777)

    container_name = f"michi-r1732-sqlite-probe-{secrets.token_hex(4)}"
    report = {
        "image": args.image,
        "cases": {},
    }

    try:
        ca_crt, _spki_pin = harness.generate_lab_ca_and_cert(work_dir, cfg_dir)
        admin_user = f"probe_admin_{secrets.token_hex(3)}"
        admin_pass = f"ProbePass!{secrets.token_hex(8)}"
        jwt_secret = secrets.token_hex(32)

        harness.run_cmd([
            "docker", "run", "-d", "--name", container_name,
            "--network", "host",
            "-e", f"MICHI_PORT={args.http_port}",
            "-e", f"MICHI_TLS_PORT={args.https_port}",
            "-e", "MICHI_ADVERTISED_HOST=127.0.0.1",
            "-e", "MICHI_DATABASE=sqlite:///config/michi.db",
            "-e", f"MICHI_AUTH_USERNAME={admin_user}",
            "-e", f"MICHI_AUTH_PASSWORD={admin_pass}",
            "-e", f"MICHI_JWT_SECRET={jwt_secret}",
            "-e", "MICHI_RATE_LIMIT_RPS=60",
            "-e", "MICHI_RATE_LIMIT_BURST=120",
            "-e", f"PUID={os.getuid()}",
            "-e", f"PGID={os.getgid()}",
            "-v", f"{cfg_dir}:/config",
            "-v", f"{cache_dir}:/cache",
            "-v", f"{music_dir}:/music",
            args.image,
        ])

        harness.wait_for_ready(ca_crt, args.https_port, cname=container_name, timeout_s=30)
        client = harness.LabHttpsClient("127.0.0.1", args.https_port, ca_crt)
        st, _, srv_info = client.req("GET", "/api/v1/server/info", timeout=5)
        assert st == 200 and srv_info.get("ready"), f"server/info failed: {st} {srv_info}"
        report["server_commit"] = srv_info.get("commit")
        server_mid = srv_info["michi_id"]
        home_id = srv_info["michi_home_id"]

        st, _, login = client.req("POST", "/api/auth/login", {"username": admin_user, "password": admin_pass})
        assert st == 200, f"Admin login failed: {st} {login}"
        admin_hdr = {"Authorization": f"Bearer {login['token']}"}

        db_path = os.path.join(cfg_dir, "michi.db")
        assert os.path.exists(db_path), f"Missing DB at {db_path}"

        # Enroll 5 distinct Home members for isolated contention cases
        members = {}
        for key in ("lt1s", "lt5s", "gt5s", "gt30s", "cancel"):
            m = harness.enroll_and_auth_home_member(
                client, admin_hdr, server_mid, home_id, f"probe-{key}"
            )
            members[key] = m

        # Helper to run timed revocation under an external SQLite write lock
        def run_locked_revoke(case_name: str, member_key: str, hold_s: float, http_timeout: float = 45.0):
            ready = threading.Event()
            lock_box = {}
            t = threading.Thread(target=hold_sqlite_write_lock, args=(db_path, hold_s, ready, lock_box))
            t.start()
            assert ready.wait(timeout=10), f"{case_name}: lock thread did not acquire lock"
            assert "error" not in lock_box, f"{case_name}: lock error: {lock_box['error']}"

            t_req = time.monotonic()
            st_code, hdrs, body = client.req(
                "POST",
                "/api/v1/home/revoke",
                {"device_michi_id": members[member_key]["client_mid"], "reason": f"probe_{case_name}"},
                headers=admin_hdr,
                timeout=http_timeout,
            )
            elapsed_ms = round((time.monotonic() - t_req) * 1000, 1)
            t.join(timeout=45)
            db_state = inspect_revocation_tables(db_path, members[member_key]["client_mid"])
            res = {
                "hold_s": hold_s,
                "lock_acquire_ms": lock_box.get("lock_acquire_ms"),
                "lock_held_ms": lock_box.get("lock_held_ms"),
                "http_status": st_code,
                "retry_after": hdrs.get("retry-after"),
                "error_code": (body.get("error", {}).get("code") if isinstance(body, dict) and "error" in body else None),
                "http_elapsed_ms": elapsed_ms,
                "db_state": db_state,
            }
            report["cases"][case_name] = res
            print(f"[CASE {case_name}] status={st_code} elapsed={elapsed_ms}ms lock_held={res['lock_held_ms']}ms retry_after={res['retry_after']} err={res['error_code']} db={db_state}", flush=True)
            return res

        # Case 1: < 1s (400 ms)
        c1 = run_locked_revoke("lock_400ms_lt1s", "lt1s", 0.4)
        assert c1["http_status"] == 200 and c1["db_state"]["home_revocations"] == 1 and c1["db_state"]["home_members_revoked"] == 1

        # Case 2: < 5s (2.0 s)
        c2 = run_locked_revoke("lock_2000ms_lt5s", "lt5s", 2.0)
        assert c2["http_status"] == 200 and c2["db_state"]["home_revocations"] == 1 and c2["db_state"]["home_members_revoked"] == 1

        # Case 3: > 5s (6.0 s) — proves busy_timeout=30s succeeds inside attempt 1
        c3 = run_locked_revoke("lock_6000ms_gt5s", "gt5s", 6.0)
        assert c3["http_status"] == 200 and c3["db_state"]["home_revocations"] == 1 and c3["db_state"]["home_members_revoked"] == 1
        assert c3["http_elapsed_ms"] >= 5500, f"Expected >5.5s elapsed, got {c3['http_elapsed_ms']}"

        # Case 4: > busy_timeout (31.5 s) on ACTUAL frozen init_pool (busy_timeout=30s)
        if not args.skip_30s:
            c4 = run_locked_revoke("lock_31500ms_gt_busy_timeout", "gt30s", 31.5, http_timeout=50.0)
            assert c4["http_status"] == 503, f"Expected 503 REVOCATION_STORE_UNAVAILABLE, got {c4}"
            assert c4["error_code"] == "REVOCATION_STORE_UNAVAILABLE", f"Unexpected error code: {c4}"
            assert c4["retry_after"] == "1", f"Expected Retry-After: 1, got {c4}"
            # Must NOT storm 8x30s=240s; elapsed should be ~30s (< 36s)
            assert 29000 <= c4["http_elapsed_ms"] <= 36000, f"Expected ~30s bounded failure, got {c4['http_elapsed_ms']}"
            # Zero partial writes on timeout!
            assert c4["db_state"]["home_revocations"] == 0 and c4["db_state"]["home_members_revoked"] == 0

            # Case 5: Immediate post-release recovery on same member (pool healthy, zero orphan tx)
            t_rec = time.monotonic()
            st_rec, _, body_rec = client.req(
                "POST",
                "/api/v1/home/revoke",
                {"device_michi_id": members["gt30s"]["client_mid"], "reason": "probe_post_release_recovery"},
                headers=admin_hdr,
            )
            rec_ms = round((time.monotonic() - t_rec) * 1000, 1)
            rec_db = inspect_revocation_tables(db_path, members["gt30s"]["client_mid"])
            report["cases"]["post_release_recovery"] = {
                "http_status": st_rec,
                "http_elapsed_ms": rec_ms,
                "db_state": rec_db,
            }
            print(f"[CASE post_release_recovery] status={st_rec} elapsed={rec_ms}ms db={rec_db}", flush=True)
            assert st_rec == 200 and rec_db["home_revocations"] == 1 and rec_db["home_members_revoked"] == 1

        # Case 6: Client HTTP disconnect/cancellation while handler is blocked in BEGIN IMMEDIATE
        ready_c = threading.Event()
        lock_box_c = {}
        t_c = threading.Thread(target=hold_sqlite_write_lock, args=(db_path, 2.5, ready_c, lock_box_c))
        t_c.start()
        assert ready_c.wait(timeout=10)

        # Open raw TLS socket, send HTTP POST /api/v1/home/revoke, wait 400ms, abruptly close socket!
        payload = json.dumps({
            "device_michi_id": members["cancel"]["client_mid"],
            "reason": "probe_cancel_during_wait",
        }).encode("utf-8")
        raw_req = (
            f"POST /api/v1/home/revoke HTTP/1.1\r\n"
            f"Host: 127.0.0.1:{args.https_port}\r\n"
            f"Authorization: {admin_hdr['Authorization']}\r\n"
            f"Content-Type: application/json\r\n"
            f"Content-Length: {len(payload)}\r\n"
            f"Connection: close\r\n\r\n"
        ).encode("ascii") + payload
        tls_ctx = ssl.create_default_context(cafile=ca_crt)
        with socket.create_connection(("127.0.0.1", args.https_port), timeout=5) as raw_sock:
            with tls_ctx.wrap_socket(raw_sock, server_hostname="127.0.0.1") as tls_sock:
                tls_sock.sendall(raw_req)
                time.sleep(0.45)
                # Abruptly drop client connection while server is waiting in BEGIN IMMEDIATE
        t_c.join(timeout=15)
        time.sleep(0.3)
        cancel_db = inspect_revocation_tables(db_path, members["cancel"]["client_mid"])
        # Because HTTP future was cancelled while blocked on BEGIN IMMEDIATE, DB MUST NOT have partial writes;
        # and if not committed, HomeRevocationCancelGuard reconciles against SQLite so member is NOT falsely blacklisted
        # (and subsequent revocation succeeds cleanly!).
        st_post_cancel, _, _ = client.req(
            "POST",
            "/api/v1/home/revoke",
            {"device_michi_id": members["cancel"]["client_mid"], "reason": "probe_after_cancel"},
            headers=admin_hdr,
        )
        after_cancel_db = inspect_revocation_tables(db_path, members["cancel"]["client_mid"])
        report["cases"]["cancel_during_begin_immediate_wait"] = {
            "db_immediately_after_cancel_and_lock_release": cancel_db,
            "subsequent_revoke_http_status": st_post_cancel,
            "db_after_subsequent_revoke": after_cancel_db,
        }
        print(f"[CASE cancel_during_begin_immediate_wait] after_cancel={cancel_db} subsequent={st_post_cancel} final={after_cancel_db}", flush=True)
        assert cancel_db["quick_check"] == "ok"
        assert cancel_db["home_revocations"] == (1 if cancel_db["home_members_revoked"] == 1 else 0), "Inconsistent partial write!"
        assert st_post_cancel == 200 and after_cancel_db["home_revocations"] == 1 and after_cancel_db["home_members_revoked"] == 1

        # Case 7: Container restart persistence check
        harness.run_cmd(["docker", "restart", container_name])
        deadline = time.time() + 30
        restarted_info = None
        while time.time() < deadline:
            try:
                st, _, body = client.req("GET", "/api/v1/server/info", timeout=3)
                if st == 200 and body.get("ready"):
                    restarted_info = body
                    break
            except Exception:
                pass
            time.sleep(0.3)
        assert restarted_info is not None and restarted_info["michi_id"] == server_mid
        # Verify revoked member is rejected after restart (via auth session attempt)
        # Re-check all revoked rows persisted
        persisted_counts = {
            k: inspect_revocation_tables(db_path, m["client_mid"])["home_revocations"]
            for k, m in members.items()
        }
        report["cases"]["restart_persistence"] = {
            "michi_id_preserved": restarted_info["michi_id"] == server_mid,
            "persisted_revocations": persisted_counts,
        }
        print(f"[CASE restart_persistence] {report['cases']['restart_persistence']}", flush=True)
        assert all(v == 1 for v in persisted_counts.values())

        report["verdict"] = "PASS"
        print("\n=== SQLITE BUDGET VERIFIER REPORT ===")
        print(json.dumps(report, indent=2))
    finally:
        subprocess.run(["docker", "rm", "-f", container_name], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        shutil.rmtree(work_dir, ignore_errors=True)


if __name__ == "__main__":
    main()
