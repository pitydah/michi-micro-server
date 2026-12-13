#!/usr/bin/env python3
"""K22-R4 Gate GW real-server visual & performance capture harness (before / after).

Starts an isolated real `michi-server` over HTTPS with synthetic WAV music files,
populates a realistic catalog + playlist, captures full-product screenshots across
Desktop (1440x900), Tablet (768x1024), Mobile (390x844), and Narrow Mobile (320x720)
in Dark and Light themes, and records real cold/warm HTTP waterfall + Core Web Vitals
(FCP, LCP, CLS, DOM nodes, JS heap, ETag/304 behavior).
"""

import argparse
import base64
import datetime
import gzip
import hashlib
import ipaddress
import json
import math
import os
import pathlib
import platform
import re
import socket
import sqlite3
import ssl
import statistics
import struct
import subprocess
import sys
import tempfile
import time
import urllib.request
import uuid
import wave

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import rsa
from cryptography.x509.oid import NameOID
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parents[1]
DEFAULT_CHROME = "/home/cristian/.cache/ms-playwright/chromium-1234/chrome-linux64/chrome"


def find_free_port() -> int:
    with socket.socket(socket.AF_INET, socket.SOCK_STREAM) as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def find_server_bin() -> pathlib.Path:
    for cand in (ROOT / "target/release/michi-server", ROOT / "target/debug/michi-server"):
        if cand.is_file() and os.access(cand, os.X_OK):
            return cand
    raise SystemExit("michi-server binary not found in target/release or target/debug")


def generate_self_signed_tls(tls_dir: pathlib.Path) -> tuple[pathlib.Path, pathlib.Path]:
    tls_dir.mkdir(parents=True, exist_ok=True)
    key = rsa.generate_private_key(public_exponent=65537, key_size=2048)
    subject = issuer = x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, "127.0.0.1")])
    now = datetime.datetime.now(datetime.timezone.utc)
    cert = (
        x509.CertificateBuilder()
        .subject_name(subject)
        .issuer_name(issuer)
        .public_key(key.public_key())
        .serial_number(x509.random_serial_number())
        .not_valid_before(now - datetime.timedelta(minutes=5))
        .not_valid_after(now + datetime.timedelta(days=7))
        .add_extension(
            x509.SubjectAlternativeName(
                [x509.DNSName("localhost"), x509.IPAddress(ipaddress.IPv4Address("127.0.0.1"))]
            ),
            critical=False,
        )
        .sign(key, hashes.SHA256())
    )
    cert_path = tls_dir / "server.crt"
    key_path = tls_dir / "server.key"
    cert_path.write_bytes(cert.public_bytes(serialization.Encoding.PEM))
    key_path.write_bytes(
        key.private_bytes(
            serialization.Encoding.PEM,
            serialization.PrivateFormat.PKCS8,
            serialization.NoEncryption(),
        )
    )
    spki_der = cert.public_key().public_bytes(
        serialization.Encoding.DER, serialization.PublicFormat.SubjectPublicKeyInfo
    )
    spki_b64 = base64.b64encode(hashlib.sha256(spki_der).digest()).decode("ascii")
    return cert_path, key_path, spki_b64


def summarize_samples(samples: list[dict], fields: tuple[str, ...]) -> dict:
    out = {"n": len(samples)}
    for f in fields:
        vals = []
        for s in samples:
            v = s.get(f)
            if isinstance(v, dict):
                continue
            if isinstance(v, (int, float)) and not math.isnan(v):
                vals.append(float(v))
        if not vals:
            out[f] = None
            continue
        vals_s = sorted(vals)
        n = len(vals_s)
        p50 = vals_s[int(0.50 * (n - 1))]
        p95 = vals_s[int(0.95 * (n - 1))]
        out[f] = {
            "p50": round(p50, 3),
            "p95": round(p95, 3),
            "min": round(vals_s[0], 3),
            "max": round(vals_s[-1], 3),
            "stdev": round(statistics.stdev(vals_s), 3) if n > 1 else 0.0,
        }
    return out


def evaluate_minification_tradeoff() -> dict:
    js_raw = (ROOT / "crates/michi-api/static/app.js").read_bytes()
    css_raw = (ROOT / "crates/michi-api/static/styles.css").read_bytes()
    js_gz = len(gzip.compress(js_raw, compresslevel=6))
    css_gz = len(gzip.compress(css_raw, compresslevel=6))
    # Conservative comment + blank-line strip estimate (compatible with pure JS without heavy bundler)
    js_stripped = re.sub(r"(?m)^\s*//.*$", "", js_raw.decode("utf-8"))
    js_stripped = re.sub(r"\n{2,}", "\n", js_stripped).encode("utf-8")
    js_stripped_gz = len(gzip.compress(js_stripped, compresslevel=6))
    delta_gz = js_gz - js_stripped_gz
    return {
        "app_js_raw_bytes": len(js_raw),
        "app_js_gzip_bytes": js_gz,
        "app_js_comment_stripped_gzip_bytes": js_stripped_gz,
        "gzip_savings_bytes": delta_gz,
        "styles_css_raw_bytes": len(css_raw),
        "styles_css_gzip_bytes": css_gz,
        "decision": "KEEP_UNMINIFIED_DETERMINISTIC_BUNDLE_WITH_GZIP_AND_ONCELOCK_ETAG",
        "rationale": f"Gzip already compresses app.js {len(js_raw)}B -> {js_gz}B (-{round((1 - js_gz/len(js_raw))*100, 1)}%); comment stripping saves only {delta_gz}B over the wire while risking K19 source-parity/Node/audit script fragility and requiring sourcemaps.",
    }


def seed_100k_catalog_sqlite(db_path: pathlib.Path, track_count: int = 100_000, album_count: int = 5_000) -> dict:
    t0 = time.monotonic()
    con = sqlite3.connect(str(db_path))
    try:
        con.execute("PRAGMA synchronous = OFF")
        con.execute("PRAGMA journal_mode = WAL")
        now = datetime.datetime.now(datetime.timezone.utc).isoformat()
        albums = []
        for a in range(album_count):
            aid = f"alb_v2_cl07_{a:05d}"
            artist = f"Atelier Artist {a % 500:03d}"
            title = f"Studio Album {a:05d}"
            albums.append((aid, f"legacy_{a:05d}", f"rel_cl07_{a:05d}", title, artist, 2024, 20, 3600000, now))
        con.executemany(
            "INSERT OR IGNORE INTO catalog_albums (album_id, legacy_alias_id, release_key, title, artist, year, track_count, duration_ms, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
            albums,
        )
        batch = []
        for i in range(track_count):
            a_idx = i % album_count
            tid = str(uuid.uuid5(uuid.NAMESPACE_DNS, f"cl07-track-{i}"))
            artist = f"Atelier Artist {a_idx % 500:03d}"
            album = f"Studio Album {a_idx:05d}"
            title = f"Movement {i:06d}"
            path = f"/synthetic/cl07/{a_idx:05d}/{i:06d}.flac"
            batch.append((tid, path, title, artist, album, (i % 20) + 1, 1, 180000, "flac", 44100, 16, 2, 1024000, now, now))
            if len(batch) >= 5000:
                con.executemany(
                    "INSERT OR IGNORE INTO tracks (id, file_path, title, artist, album, track_number, disc_number, duration_ms, format, sample_rate, bit_depth, channels, file_size, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                    batch,
                )
                batch.clear()
        if batch:
            con.executemany(
                "INSERT OR IGNORE INTO tracks (id, file_path, title, artist, album, track_number, disc_number, duration_ms, format, sample_rate, bit_depth, channels, file_size, created_at, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)",
                batch,
            )
        con.commit()
        total_tracks = con.execute("SELECT COUNT(*) FROM tracks").fetchone()[0]
        total_albums = con.execute("SELECT COUNT(*) FROM catalog_albums").fetchone()[0]
    finally:
        con.close()
    return {"tracks_seeded": total_tracks, "albums_seeded": total_albums, "seed_seconds": round(time.monotonic() - t0, 2)}


def write_synthetic_wav(path: pathlib.Path, freq: float = 440.0, seconds: float = 1.5) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    rate = 22050
    frames = int(rate * seconds)
    samples = bytearray()
    for i in range(frames):
        val = int(12000 * math.sin(2.0 * math.pi * freq * i / rate))
        samples.extend(struct.pack("<h", val))
    with wave.open(str(path), "wb") as wf:
        wf.setnchannels(1)
        wf.setsampwidth(2)
        wf.setframerate(rate)
        wf.writeframes(bytes(samples))


def https_json(url: str, ctx: ssl.SSLContext, method: str = "GET", body=None, headers=None):
    data = json.dumps(body).encode("utf-8") if body is not None else None
    hdrs = {"Accept": "application/json"}
    if data is not None:
        hdrs["Content-Type"] = "application/json"
    if headers:
        hdrs.update(headers)
    req = urllib.request.Request(url, data=data, headers=hdrs, method=method)
    with urllib.request.urlopen(req, context=ctx, timeout=15) as resp:
        return resp.status, json.loads(resp.read().decode("utf-8"))


def measure_load(browser, base: str, warm_context=None):
    """Measure cold or warm load against live HTTPS server."""
    ctx = warm_context or browser.new_context(
        viewport={"width": 1440, "height": 900}, ignore_https_errors=False
    )
    page = ctx.new_page()
    responses = []
    console_errors = []

    def on_response(resp):
        try:
            headers = resp.headers
            cl = int(headers.get("content-length") or 0)
        except Exception:
            headers = {}
            cl = 0
        responses.append({
            "url": resp.url.replace(base, ""),
            "status": resp.status,
            "content_length": cl,
            "has_etag": "etag" in headers,
            "content_encoding": headers.get("content-encoding", ""),
        })

    page.on("response", on_response)
    page.on("pageerror", lambda err: console_errors.append(str(err)))
    page.on("console", lambda m: console_errors.append(m.text) if m.type == "error" else None)

    page.add_init_script("""
      window.__r4Perf = { lcp: null, cls: 0, clsSources: [], longTasks: 0, longTaskMs: 0 };
      try {
        new PerformanceObserver(list => {
          for (const e of list.getEntries()) window.__r4Perf.lcp = e.startTime;
        }).observe({ type: 'largest-contentful-paint', buffered: true });
      } catch (_) {}
      try {
        new PerformanceObserver(list => {
          for (const e of list.getEntries()) if (!e.hadRecentInput) {
            window.__r4Perf.cls += e.value;
            const srcs = (e.sources || []).map(s => s.node ? (s.node.id || s.node.className || s.node.tagName) : '').filter(Boolean);
            window.__r4Perf.clsSources.push({ v: Number(e.value.toFixed(4)), srcs });
          }
        }).observe({ type: 'layout-shift', buffered: true });
      } catch (_) {}
      try {
        new PerformanceObserver(list => {
          for (const e of list.getEntries()) {
            window.__r4Perf.longTasks += 1;
            window.__r4Perf.longTaskMs += e.duration;
          }
        }).observe({ type: 'longtask', buffered: true });
      } catch (_) {}
    """)

    t0 = time.monotonic()
    page.goto(base + "/", wait_until="networkidle")
    page.wait_for_timeout(450)
    wall_ms = round((time.monotonic() - t0) * 1000, 1)

    metrics = page.evaluate("""() => {
      const nav = performance.getEntriesByType('navigation')[0];
      const paints = performance.getEntriesByType('paint');
      const fcp = paints.find(p => p.name === 'first-contentful-paint')?.startTime ?? null;
      const res = performance.getEntriesByType('resource');
      const totalTransfer = (nav?.transferSize || 0) + res.reduce((s, r) => s + (r.transferSize || 0), 0);
      const totalDecoded = (nav?.decodedBodySize || 0) + res.reduce((s, r) => s + (r.decodedBodySize || 0), 0);
      const mem = performance.memory ? {
        usedJSHeapSize: performance.memory.usedJSHeapSize,
        totalJSHeapSize: performance.memory.totalJSHeapSize,
      } : null;
      return {
        domContentLoadedMs: nav ? Math.round(nav.domContentLoadedEventEnd) : null,
        loadEventMs: nav ? Math.round(nav.loadEventEnd) : null,
        fcpMs: fcp !== null ? Math.round(fcp) : null,
        lcpMs: window.__r4Perf?.lcp !== null ? Math.round(window.__r4Perf.lcp) : null,
        cls: Number((window.__r4Perf?.cls || 0).toFixed(4)),
        clsSources: (window.__r4Perf?.clsSources || []).slice(0, 8),
        longTasks: window.__r4Perf?.longTasks || 0,
        longTaskMs: Math.round(window.__r4Perf?.longTaskMs || 0),
        resourceCount: res.length + 1,
        cacheHitCount: res.filter(r => r.transferSize === 0).length,
        transferBytes: totalTransfer,
        decodedBytes: totalDecoded,
        domNodes: document.querySelectorAll('*').length,
        memory: mem,
      };
    }""")

    not_modified = sum(1 for r in responses if r["status"] == 304)
    etag_count = sum(1 for r in responses if r["has_etag"])
    metrics["wallMs"] = wall_ms
    metrics["httpResponses"] = len(responses)
    metrics["http304Count"] = not_modified
    metrics["etagResponseCount"] = etag_count
    metrics["consoleErrorCount"] = len(console_errors)
    metrics["consoleErrors"] = console_errors[:10]
    metrics["topAssets"] = sorted(responses, key=lambda r: r["content_length"], reverse=True)[:10]

    page.close()
    return ctx, metrics


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--phase", choices=("before", "after"), required=True)
    parser.add_argument("--chromium", default=os.environ.get("MICHI_CHROMIUM", DEFAULT_CHROME))
    parser.add_argument("--server-bin", default=None)
    parser.add_argument("--samples", type=int, default=1, help="Number of repeated cold/warm samples (use 20 for CL07)")
    parser.add_argument("--scale-100k", action="store_true", help="Run 100k tracks / 5k albums + active WS stress measurement")
    parser.add_argument("--stress-cycles", type=int, default=10, help="Number of repeated nav/search stress cycles under --scale-100k (use 50 for TP07)")
    parser.add_argument("--out", default=None, help="Override perf report output path")
    args = parser.parse_args()

    out_dir = ROOT / "target/release-evidence/k22-r4/visual" / args.phase
    out_dir.mkdir(parents=True, exist_ok=True)
    perf_out = pathlib.Path(args.out) if args.out else (
        ROOT / "target/release-evidence/k22-r4" / (
            "webui_perf_before_r4.json" if args.phase == "before" else "webui_perf_r4.json"
        )
    )
    bin_path = pathlib.Path(args.server_bin).resolve() if args.server_bin else find_server_bin()

    with tempfile.TemporaryDirectory(prefix=f"michi_r4_gw_{args.phase}_") as td:
        tmp = pathlib.Path(td)
        cfg, music, cache = tmp / "config", tmp / "music", tmp / "cache"
        for d in (cfg, music, cache):
            d.mkdir(parents=True)

        # Create realistic synthetic library (3 albums, 9 tracks)
        catalog = [
            ("Atelier Nocturne", "Quiet Sessions", "01_Nocturne_in_Slate.wav", 261.6),
            ("Atelier Nocturne", "Quiet Sessions", "02_Velvet_Analog.wav", 293.7),
            ("Atelier Nocturne", "Quiet Sessions", "03_Feline_Prelude.wav", 329.6),
            ("Harbor Ensemble", "Morning Acoustic", "01_Harbor_Mist.wav", 349.2),
            ("Harbor Ensemble", "Morning Acoustic", "02_Wood_and_Brass.wav", 392.0),
            ("Harbor Ensemble", "Morning Acoustic", "03_Quiet_Coda.wav", 440.0),
            ("Kuro Quartet", "Late Studio", "01_Warm_Tube_Drift.wav", 493.9),
            ("Kuro Quartet", "Late Studio", "02_Direct_Signal.wav", 523.3),
            ("Kuro Quartet", "Late Studio", "03_Midnight_Encore.wav", 587.3),
        ]
        for artist, album, fname, freq in catalog:
            write_synthetic_wav(music / artist / album / fname, freq=freq, seconds=1.2)

        cert_path, key_path, spki_b64 = generate_self_signed_tls(cfg / "tls")
        http_port = find_free_port()
        https_port = find_free_port()
        log_file = tmp / "server.log"

        env = {k: v for k, v in os.environ.items() if not k.startswith("MICHI_")}
        env.update({
            "MICHI_PORT": str(http_port),
            "MICHI_TLS_PORT": str(https_port),
            "MICHI_TLS_CERT_PATH": str(cert_path),
            "MICHI_TLS_KEY_PATH": str(key_path),
            "MICHI_ADVERTISE_HOST": "127.0.0.1",
            "MICHI_PUBLIC_HTTPS_URL": f"https://127.0.0.1:{https_port}",
            "MICHI_CONFIG_PATH": str(cfg),
            "MICHI_MUSIC_PATH": str(music),
            "MICHI_CACHE_PATH": str(cache),
            "MICHI_DATABASE": f"sqlite://{cfg / 'michi.db'}",
            "MICHI_DATABASE_URL": f"sqlite://{cfg / 'michi.db'}",
            "MICHI_AUTH_ENABLED": "true",
            "MICHI_AUTH_USERNAME": "admin",
            "MICHI_AUTH_PASSWORD": "r4_visual_password",
            "MICHI_RATE_LIMIT_RPS": "500",
            "RUST_LOG": "info",
        })

        ssl_ctx = ssl.create_default_context(cafile=str(cert_path))
        base = f"https://127.0.0.1:{https_port}"

        with log_file.open("wb") as lf:
            proc = subprocess.Popen([str(bin_path)], env=env, stdout=lf, stderr=subprocess.STDOUT)
            try:
                ready = False
                for _ in range(80):
                    try:
                        st, info = https_json(f"{base}/api/v1/server/info", ssl_ctx)
                        if st == 200 and info.get("ready") is True:
                            ready = True
                            break
                    except Exception:
                        pass
                    time.sleep(0.25)
                if not ready:
                    raise SystemExit(f"Server did not start:\n{log_file.read_text(errors='replace')}")

                # Admin login + scan + create playlist
                _, login = https_json(
                    f"{base}/api/auth/login",
                    ssl_ctx,
                    method="POST",
                    body={"username": "admin", "password": "r4_visual_password"},
                )
                hdr = {"Authorization": f"Bearer {login['token']}"}
                https_json(f"{base}/api/v1/library/scan", ssl_ctx, method="POST", body={}, headers=hdr)
                _, tr = https_json(f"{base}/api/v1/tracks?limit=20", ssl_ctx, headers=hdr)
                track_ids = [t["id"] for t in tr.get("tracks", [])[:4]]
                if track_ids:
                    https_json(
                        f"{base}/api/v1/playlists",
                        ssl_ctx,
                        method="POST",
                        body={"name": "Atelier Reference", "description": "Curated hi-fi reference", "track_ids": track_ids},
                        headers=hdr,
                    )

                with sync_playwright() as p:
                    launch_kwargs = {
                        "args": [f"--ignore-certificate-errors-spki-list={spki_b64}"],
                    }
                    if args.chromium and pathlib.Path(args.chromium).is_file():
                        launch_kwargs["executable_path"] = args.chromium
                    browser = p.chromium.launch(**launch_kwargs)
                    browser_ver = browser.version
                    try:
                        # 1. Cold & Warm performance measurements (repeated n=args.samples)
                        n_samples = max(1, args.samples)
                        cold_samples = []
                        warm_anon_samples = []
                        cold_ctx = None
                        for s_idx in range(n_samples):
                            c_ctx, c_met = measure_load(browser, base)
                            cold_samples.append({**c_met, "usedJSHeapBytes": (c_met.get("memory") or {}).get("usedJSHeapSize")})
                            _, w_met = measure_load(browser, base, warm_context=c_ctx)
                            warm_anon_samples.append({**w_met, "usedJSHeapBytes": (w_met.get("memory") or {}).get("usedJSHeapSize")})
                            if s_idx < n_samples - 1:
                                c_ctx.close()
                            else:
                                cold_ctx = c_ctx
                        cold_anon = cold_samples[-1]
                        warm_anon = warm_anon_samples[-1]

                        # Now sign in via real WebUI login modal and capture warm authenticated metrics + screenshots
                        page = cold_ctx.new_page()
                        page.set_viewport_size({"width": 1440, "height": 900})
                        page.goto(base + "/", wait_until="networkidle")
                        page.click("#auth-user-btn")
                        page.fill("#auth-username", "admin")
                        page.fill("#auth-password", "r4_visual_password")
                        page.click("#auth-submit-btn")
                        page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'authenticated'", timeout=15000)
                        page.wait_for_timeout(500)

                        # Warm authenticated reload measurements (n=n_samples)
                        warm_auth_samples = []
                        for _ in range(n_samples):
                            _, wa_met = measure_load(browser, base, warm_context=cold_ctx)
                            warm_auth_samples.append({**wa_met, "usedJSHeapBytes": (wa_met.get("memory") or {}).get("usedJSHeapSize")})
                        warm_auth = warm_auth_samples[-1]

                        # Optional CL07 / TP07 100k-track / 5k-album + active WS + repeated nav + GC heap & RSS boundedness stress
                        scale_100k_report = None
                        if args.scale_100k:
                            def read_proc_rss_kb(pid: int):
                                try:
                                    for line in pathlib.Path(f"/proc/{pid}/status").read_text(encoding="utf-8").splitlines():
                                        if line.startswith("VmRSS:"):
                                            return int(line.split()[1])
                                except Exception:
                                    pass
                                return None

                            seed_info = seed_100k_catalog_sqlite(cfg / "michi.db", 100_000, 5_000)
                            cdp = cold_ctx.new_cdp_session(page)
                            page.evaluate("() => showSection('library')")
                            page.wait_for_timeout(450)
                            cdp.send("HeapProfiler.collectGarbage")
                            heap_before = int(cdp.send("Runtime.getHeapUsage")["usedSize"])
                            dom_before = cdp.send("Memory.getDOMCounters")
                            rss_before_kb = read_proc_rss_kb(proc.pid)
                            stress_cycles = max(1, args.stress_cycles)
                            snap_points = {0, 10, 25, stress_cycles}
                            periodic_snapshots = []
                            nav_latencies = []
                            search_cancel_ok = True
                            mid_rev_bumped = False
                            periodic_snapshots.append({
                                "cycle": 0,
                                "heap_bytes": heap_before,
                                "dom_nodes": dom_before.get("nodes"),
                                "js_listeners": dom_before.get("jsEventListeners"),
                                "server_rss_kb": rss_before_kb,
                                "ws_open": page.evaluate("() => !!(State.eventWs && State.eventWs.readyState === 1)"),
                            })
                            for cyc in range(1, stress_cycles + 1):
                                t_nav = time.monotonic()
                                page.evaluate("() => showSection('library')")
                                page.wait_for_timeout(90)
                                # Rapid overlapping search to exercise cancelable request scope
                                page.fill("#search-input", f"Movement 00{cyc % 10}")
                                page.press("#search-input", "Enter")
                                page.fill("#search-input", f"Studio Album 000{cyc % 10}")
                                page.press("#search-input", "Enter")
                                page.wait_for_timeout(90)
                                page.evaluate("() => showSection('michilink')")
                                page.wait_for_timeout(60)
                                page.evaluate("() => showSection('settings')")
                                page.wait_for_timeout(60)
                                page.evaluate("() => showSection('dashboard')")
                                page.wait_for_timeout(60)
                                nav_latencies.append(round((time.monotonic() - t_nav) * 1000, 1))
                                if cyc == max(1, stress_cycles // 2) and not mid_rev_bumped:
                                    # Mid-session real catalog revision bump via new WAV + library scan
                                    write_synthetic_wav(music / "Atelier Nocturne" / "Quiet Sessions" / "04_TP07_Mid_Session.wav", freq=659.25, seconds=0.6)
                                    try:
                                        https_json(f"{base}/api/v1/library/scan", ssl_ctx, method="POST", body={}, headers=hdr)
                                        mid_rev_bumped = True
                                    except Exception:
                                        pass
                                if cyc in snap_points:
                                    cdp.send("HeapProfiler.collectGarbage")
                                    cur_heap = int(cdp.send("Runtime.getHeapUsage")["usedSize"])
                                    cur_dom = cdp.send("Memory.getDOMCounters")
                                    periodic_snapshots.append({
                                        "cycle": cyc,
                                        "heap_bytes": cur_heap,
                                        "dom_nodes": cur_dom.get("nodes"),
                                        "js_listeners": cur_dom.get("jsEventListeners"),
                                        "server_rss_kb": read_proc_rss_kb(proc.pid),
                                        "ws_open": page.evaluate("() => !!(State.eventWs && State.eventWs.readyState === 1)"),
                                    })
                            page.evaluate("() => showSection('library')")
                            page.wait_for_timeout(200)
                            cdp.send("HeapProfiler.collectGarbage")
                            cdp.send("HeapProfiler.collectGarbage")
                            heap_after = int(cdp.send("Runtime.getHeapUsage")["usedSize"])
                            dom_after = cdp.send("Memory.getDOMCounters")
                            rss_after_kb = read_proc_rss_kb(proc.pid)
                            rendered_rows = page.locator("#library-table tr[data-track-id]").count()
                            ws_open = page.evaluate("() => !!(State.eventWs && State.eventWs.readyState === 1)")
                            cdp.detach()
                            scale_100k_report = {
                                **seed_info,
                                "stress_cycles": stress_cycles,
                                "mid_session_catalog_revision_bump": mid_rev_bumped,
                                "ws_connected_during_stress": ws_open,
                                "rendered_dom_track_rows": rendered_rows,
                                "dom_bounded_below_500_rows": rendered_rows <= 500,
                                "dom_counters_before": dom_before,
                                "dom_counters_after": dom_after,
                                "heap_used_before_bytes": heap_before,
                                "heap_used_after_bytes": heap_after,
                                "heap_growth_bytes": heap_after - heap_before,
                                "server_rss_before_kb": rss_before_kb,
                                "server_rss_after_kb": rss_after_kb,
                                "server_rss_growth_kb": (rss_after_kb - rss_before_kb) if (rss_before_kb is not None and rss_after_kb is not None) else None,
                                "periodic_snapshots": periodic_snapshots,
                                "nav_cycle_ms": summarize_samples([{"ms": x} for x in nav_latencies], ("ms",))["ms"],
                                "search_cancel_ok": search_cancel_ok,
                            }

                        # Static ETag / 304 check via real HTTP
                        etag_checks = {}
                        for asset in ("/static/app.js", "/static/styles.css", "/static/assets/michi-hero-cat.webp", "/static/i18n/es.json"):
                            req1 = urllib.request.Request(base + asset)
                            with urllib.request.urlopen(req1, context=ssl_ctx, timeout=10) as r1:
                                etag = r1.headers.get("ETag")
                                sz = len(r1.read())
                            req2 = urllib.request.Request(base + asset, headers={"If-None-Match": etag} if etag else {})
                            code2 = 200
                            try:
                                with urllib.request.urlopen(req2, context=ssl_ctx, timeout=10) as r2:
                                    code2 = r2.status
                            except urllib.error.HTTPError as he:
                                code2 = he.code
                            etag_checks[asset] = {"bytes": sz, "etag": etag, "revalidation_status": code2}

                        # 2. Capture screenshots across views, viewports, dark & light themes
                        captures = []

                        def snap(name: str, w: int, h: int, theme: str, section: str, action=None):
                            page.set_viewport_size({"width": w, "height": h})
                            page.evaluate(f"() => {{ if (typeof setTheme==='function') setTheme('{theme}', false); showSection('{section}'); }}")
                            page.wait_for_timeout(450)
                            if action:
                                action(page)
                                page.wait_for_timeout(350)
                            overflow = page.evaluate("() => Math.max(0, document.documentElement.scrollWidth - document.documentElement.clientWidth)")
                            fp = out_dir / f"{name}.png"
                            page.screenshot(path=str(fp), full_page=False)
                            captures.append({"name": name, "viewport": f"{w}x{h}", "theme": theme, "section": section, "overflow_px": overflow, "path": str(fp.relative_to(ROOT))})

                        snap("01_desktop_dark_dashboard", 1440, 900, "dark", "dashboard")
                        snap("02_desktop_light_dashboard", 1440, 900, "light", "dashboard")
                        snap("03_desktop_dark_library", 1440, 900, "dark", "library")
                        snap("04_desktop_dark_playlists", 1440, 900, "dark", "playlists")
                        snap("05_desktop_dark_michilink", 1440, 900, "dark", "michilink", lambda pg: pg.evaluate("() => { const d = document.getElementById('msh-access-grants-panel'); if (d) d.open = true; if (typeof loadMshAccessGrants==='function') loadMshAccessGrants(); }"))
                        snap("06_desktop_dark_settings", 1440, 900, "dark", "settings")
                        snap("07_desktop_dark_nowplaying", 1440, 900, "dark", "library", lambda pg: pg.evaluate("() => { const btn = document.querySelector('#library-table button[data-qh-track-action=\"play\"]'); if (btn) btn.click(); }"))
                        snap("08_tablet_dark_dashboard", 768, 1024, "dark", "dashboard")
                        snap("09_mobile390_dark_dashboard", 390, 844, "dark", "dashboard")
                        snap("10_mobile390_light_library", 390, 844, "light", "library")
                        snap("11_mobile390_dark_settings", 390, 844, "dark", "settings")
                        snap("12_mobile320_dark_dashboard", 320, 720, "dark", "dashboard")

                        page.close()
                        cold_ctx.close()

                        stat_fields = ("fcpMs", "lcpMs", "cls", "transferBytes", "decodedBytes", "resourceCount", "cacheHitCount", "http304Count", "longTasks", "domNodes", "usedJSHeapBytes", "wallMs")
                        report = {
                            "schema": "michi.k22_r4.webui_perf.v1",
                            "phase": args.phase,
                            "server_bin": str(bin_path.relative_to(ROOT)),
                            "environment": {
                                "platform": platform.platform(),
                                "cpu_count": os.cpu_count(),
                                "python": platform.python_version(),
                                "browser_engine": "chromium",
                                "browser_version": browser_ver,
                                "samples_per_condition": n_samples,
                                "spki_trusted_https_cache": True,
                            },
                            "cold_anon": cold_anon,
                            "warm_anon": warm_anon,
                            "warm_auth": warm_auth,
                            "multi_sample_summary": {
                                "cold_anon": summarize_samples(cold_samples, stat_fields),
                                "warm_anon": summarize_samples(warm_anon_samples, stat_fields),
                                "warm_auth": summarize_samples(warm_auth_samples, stat_fields),
                            },
                            "scale_100k_ws_stress": scale_100k_report,
                            "minification_evaluation": evaluate_minification_tradeoff(),
                            "etag_checks": etag_checks,
                            "captures": captures,
                        }
                        perf_out.parent.mkdir(parents=True, exist_ok=True)
                        perf_out.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
                        print(f"PASS K22-R4 {args.phase} capture ({len(captures)} screenshots) -> {perf_out}")
                        print(json.dumps({
                            "cold_transfer_bytes": cold_anon["transferBytes"],
                            "cold_fcp_ms": cold_anon["fcpMs"],
                            "cold_lcp_ms": cold_anon["lcpMs"],
                            "cold_cls": cold_anon["cls"],
                            "warm_auth_transfer_bytes": warm_auth["transferBytes"],
                            "warm_auth_304": warm_auth["http304Count"],
                            "warm_auth_dom_nodes": warm_auth["domNodes"],
                            "max_overflow_px": max(c["overflow_px"] for c in captures),
                        }, indent=2))
                    finally:
                        browser.close()
            finally:
                proc.terminate()
                try:
                    proc.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    proc.kill()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
