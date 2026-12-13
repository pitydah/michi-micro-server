#!/usr/bin/env python3
"""K22-R4 Gate GW real-server visual & performance capture harness (before / after).

Starts an isolated real `michi-server` over HTTPS with synthetic WAV music files,
populates a realistic catalog + playlist, captures full-product screenshots across
Desktop (1440x900), Tablet (768x1024), Mobile (390x844), and Narrow Mobile (320x720)
in Dark and Light themes, and records real cold/warm HTTP waterfall + Core Web Vitals
(FCP, LCP, CLS, DOM nodes, JS heap, ETag/304 behavior).
"""

import argparse
import datetime
import ipaddress
import json
import math
import os
import pathlib
import socket
import ssl
import struct
import subprocess
import sys
import tempfile
import time
import urllib.request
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
    return cert_path, key_path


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
        viewport={"width": 1440, "height": 900}, ignore_https_errors=True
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
      window.__r4Perf = { lcp: null, cls: 0, longTasks: 0, longTaskMs: 0 };
      try {
        new PerformanceObserver(list => {
          for (const e of list.getEntries()) window.__r4Perf.lcp = e.startTime;
        }).observe({ type: 'largest-contentful-paint', buffered: true });
      } catch (_) {}
      try {
        new PerformanceObserver(list => {
          for (const e of list.getEntries()) if (!e.hadRecentInput) window.__r4Perf.cls += e.value;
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
        longTasks: window.__r4Perf?.longTasks || 0,
        longTaskMs: Math.round(window.__r4Perf?.longTaskMs || 0),
        resourceCount: res.length + 1,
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
    args = parser.parse_args()

    out_dir = ROOT / "target/release-evidence/k22-r4/visual" / args.phase
    out_dir.mkdir(parents=True, exist_ok=True)
    perf_out = ROOT / "target/release-evidence/k22-r4" / (
        "webui_perf_before_r4.json" if args.phase == "before" else "webui_perf_r4.json"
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

        cert_path, key_path = generate_self_signed_tls(cfg / "tls")
        http_port = find_free_port()
        https_port = find_free_port()
        log_file = tmp / "server.log"

        env = os.environ.copy()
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
            "MICHI_DATABASE_URL": f"sqlite://{cfg / 'michi.db'}",
            "MICHI_AUTH_ENABLED": "true",
            "MICHI_AUTH_USERNAME": "admin",
            "MICHI_AUTH_PASSWORD": "r4_visual_password",
            "MICHI_RATE_LIMIT_RPS": "200",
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
                    launch_kwargs = {}
                    if args.chromium and pathlib.Path(args.chromium).is_file():
                        launch_kwargs["executable_path"] = args.chromium
                    browser = p.chromium.launch(**launch_kwargs)
                    try:
                        # 1. Cold & Warm performance measurements (unauthenticated landing + authenticated)
                        cold_ctx, cold_anon = measure_load(browser, base)
                        _, warm_anon = measure_load(browser, base, warm_context=cold_ctx)

                        # Now sign in via real WebUI login modal and capture warm authenticated metrics + screenshots
                        page = cold_ctx.new_page()
                        page.set_viewport_size({"width": 1440, "height": 900})
                        page.goto(base + "/", wait_until="networkidle")
                        page.click("#auth-user-btn")
                        page.fill("#auth-username", "admin")
                        page.fill("#auth-password", "r4_visual_password")
                        page.click("#auth-submit-btn")
                        page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'authenticated'", timeout=15000)
                        page.wait_for_timeout(600)

                        # Warm authenticated reload measurement
                        _, warm_auth = measure_load(browser, base, warm_context=cold_ctx)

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

                        report = {
                            "schema": "michi.k22_r4.webui_perf.v1",
                            "phase": args.phase,
                            "server_bin": str(bin_path.relative_to(ROOT)),
                            "cold_anon": cold_anon,
                            "warm_anon": warm_anon,
                            "warm_auth": warm_auth,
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
