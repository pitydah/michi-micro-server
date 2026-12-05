#!/usr/bin/env python3
"""WUI-K20 Signature Polish — Deterministic Visual, Token, DOM Inventory & Diff Harness (G20-12).

Serves the exact static files from `crates/michi-api/static/` with deterministic fixture
API responses (zero real user data, zero secrets) and captures reproducible BEFORE/AFTER
screenshots across V01–V12, computed CSS tokens, DOM semantic inventory, P01–P14
geometric diagnostics, and pixel-diff / mosaic comparisons.
"""

import argparse
import functools
import hashlib
import http.server
import json
import mimetypes
import os
import pathlib
import socketserver
import threading
import time
import urllib.parse
from PIL import Image, ImageChops, ImageDraw
from playwright.sync_api import sync_playwright

ROOT = pathlib.Path(__file__).resolve().parents[1]
STATIC_DIR = ROOT / "crates/michi-api/static"

DUMMY_QR_SVG = (
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 21 21">'
    '<rect width="21" height="21" fill="#fff"/>'
    '<rect x="1" y="1" width="7" height="7" fill="#000"/>'
    '<rect x="2" y="2" width="5" height="5" fill="#fff"/>'
    '<rect x="3" y="3" width="3" height="3" fill="#000"/>'
    '<rect x="13" y="1" width="7" height="7" fill="#000"/>'
    '<rect x="14" y="2" width="5" height="5" fill="#fff"/>'
    '<rect x="15" y="3" width="3" height="3" fill="#000"/>'
    '<rect x="1" y="13" width="7" height="7" fill="#000"/>'
    '<rect x="2" y="14" width="5" height="5" fill="#fff"/>'
    '<rect x="3" y="15" width="3" height="3" fill="#000"/>'
    '<rect x="10" y="10" width="3" height="3" fill="#000"/>'
    '</svg>'
)

SAMPLE_TRACKS = [
    {
        "id": "11111111-1111-4111-8111-111111111101",
        "title": "Nocturne in E-flat Major Op. 9 No. 2 (Extended Studio Master Recording)",
        "artist": "Frédéric Chopin & Chamber Philharmonic Orchestra",
        "album": "Quiet Hi-Fi Reference Sessions Vol. 1",
        "duration_ms": 273000,
        "format": "FLAC",
        "starred": True,
        "rating": 5,
        "path": "/music/chopin/nocturne.flac",
    },
    {
        "id": "11111111-1111-4111-8111-111111111102",
        "title": "Blue in Green",
        "artist": "Miles Davis Sextet",
        "album": "Kind of Blue (1959 Mono)",
        "duration_ms": 337000,
        "format": "FLAC",
        "starred": False,
        "rating": 4,
        "path": "/music/miles/blue_in_green.flac",
    },
]

SETTINGS_FIXTURE = {
    "configured_available": True,
    "language": "es",
    "theme": "dark",
    "cover_art_enabled": True,
    "sidebar_collapsed": False,
    "sync_peers_revision": "a" * 64,
    "active": {
        "resource_profile": "balanced",
        "stream_profile": "original",
        "format_policy": "lossless",
        "job_max_concurrent": 4,
        "max_remote_bitrate": 320000,
        "remote_sync": True,
        "auto_backup_enabled": True,
        "backup_max_keep": 7,
        "reconnect_delay_max": 30,
        "dev_mode": False,
        "scrobble_enabled": False,
        "sync_name": "michi-stage-lab",
        "sync_peers": [],
        "music_paths": ["/music"],
    },
    "configured": {
        "language": "es",
        "theme": "dark",
        "cover_art_enabled": True,
        "sidebar_collapsed": False,
        "resource_profile": "balanced",
        "stream_profile": "original",
        "format_policy": "lossless",
        "job_max_concurrent": 4,
        "max_remote_bitrate": 320000,
        "remote_sync": True,
        "auto_backup_enabled": True,
        "backup_max_keep": 7,
        "reconnect_delay_max": 30,
        "dev_mode": False,
        "scrobble_enabled": False,
        "sync_name": "michi-stage-lab",
        "sync_peers": [],
        "music_paths": ["/music"],
    },
    "effective_sources": {"resource_profile": "config", "stream_profile": "environment"},
    "env_overrides": ["stream_profile"],
    "pending_restart_fields": ["job_max_concurrent"],
    "music_paths": ["/music"],
}


class FixtureState:
    def __init__(self):
        self.populated = False
        self.auth = True
        self.theme = "dark"
        self.lang = "es"
        self.scan_zero = True
        self.playing_track = None


class QuietHandler(http.server.BaseHTTPRequestHandler):
    state: FixtureState = None

    def log_message(self, format, *args):
        return

    def _send_json(self, obj, code=200):
        data = json.dumps(obj).encode("utf-8")
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def _send_bytes(self, data, ct, code=200):
        self.send_response(code)
        self.send_header("Content-Type", ct)
        self.send_header("X-Content-Type-Options", "nosniff")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        parsed = urllib.parse.urlparse(self.path)
        path = parsed.path
        st = self.state

        if path in ("/", "/index.html"):
            html = (STATIC_DIR / "index.html").read_text("utf-8").replace("__MICHI_ASSET_HASH__", "k20fixture")
            return self._send_bytes(html.encode("utf-8"), "text/html; charset=utf-8")
        if path.startswith("/static/i18n/"):
            lang = path[len("/static/i18n/"):].removesuffix(".json")
            f = (STATIC_DIR / "i18n" / f"{lang}.json").resolve()
            if not f.is_file():
                return self._send_bytes(b"not found", "text/plain", 404)
            return self._send_bytes(f.read_bytes(), "application/json; charset=utf-8")
        if path.startswith("/static/"):
            rel = path[len("/static/"):]
            f = (STATIC_DIR / rel).resolve()
            if not str(f).startswith(str(STATIC_DIR.resolve())) or not f.is_file():
                return self._send_bytes(b"not found", "text/plain", 404)
            ct = mimetypes.guess_type(str(f))[0] or "application/octet-stream"
            if f.suffix == ".svg":
                ct = "image/svg+xml"
            elif f.suffix == ".css":
                ct = "text/css; charset=utf-8"
            elif f.suffix == ".js":
                ct = "application/javascript; charset=utf-8"
            return self._send_bytes(f.read_bytes(), ct)

        if path == "/health/live":
            return self._send_bytes(b"OK", "text/plain")
        if path == "/health/ready":
            return self._send_json({"status": "ok"})
        if path == "/api/auth/check":
            return self._send_json({
                "enabled": True,
                "authenticated": st.auth,
                "id": "fixture-admin-id" if st.auth else None,
                "username": "admin" if st.auth else None,
                "is_admin": st.auth,
                "registration_allowed": False,
            })
        if path == "/api/v1/server/info":
            return self._send_json({
                "service": "michi-micro-server",
                "name": "Michi Micro Server",
                "server_id": "02e806d1-7a27-45db-bc6a-36b4870f72b4",
                "server_boot_id": "boot-fixture-001",
                "version": "1.0.0-rc.4",
                "api_version": "v1",
                "ready": True,
                "tls_ready": True,
                "tls_port": 9443,
                "uptime_seconds": 3725,
                "michi_id": "C2CpCD00Ijl1pDATepJPVwL2HH2157OHZg6yThky5N0",
                "michi_home_id": "G5nRxDjvrj6geg9ZGmnrTiyy1EJR26vJBO7Me1epVLs",
                "public_key": "ouoAt35spZ-UNPSOa0ruoen4ASCyaCuYAXJV8HJYT7Y",
                "features": {"library": True, "search": True, "streaming": True, "home_tls_spki_pinned": True},
            })
        if path == "/api/v1/status":
            return self._send_json({
                "status": "ok",
                "healthy": True,
                "degraded": False,
                "database": "connected",
                "uptime_seconds": 3725,
                "version": "1.0.0-rc.4",
                "server_id": "02e806d1-7a27-45db-bc6a-36b4870f72b4",
                "music_paths": ["/music"],
                "tracks_count": len(SAMPLE_TRACKS) if st.populated else 0,
                "modules": [
                    {"name": "library", "enabled": True, "status": "ok"},
                    {"name": "streaming", "enabled": True, "status": "ok"},
                    {"name": "discovery", "enabled": True, "status": "ok"},
                ],
            })
        if path in ("/api/v1/home/dashboard", "/api/v1/dashboard"):
            tracks = SAMPLE_TRACKS if st.populated else []
            play = (
                {"has_current": True, "title": st.playing_track["title"], "artist": st.playing_track["artist"], "state": "playing"}
                if st.playing_track
                else {"has_current": False, "state": "idle"}
            )
            return self._send_json({
                "library": {
                    "tracks": len(tracks),
                    "albums": 2 if st.populated else 0,
                    "artists": 2 if st.populated else 0,
                    "total_duration_ms": 610000 if st.populated else 0,
                },
                "health": {"missing_files": 0},
                "playback": play,
            })
        if path == "/api/v1/tracks":
            tracks = SAMPLE_TRACKS if st.populated else []
            return self._send_json({"tracks": tracks, "total": len(tracks), "limit": 100, "offset": 0})
        if path == "/api/v1/settings":
            cfg = json.loads(json.dumps(SETTINGS_FIXTURE))
            cfg["theme"] = st.theme
            cfg["configured"]["theme"] = st.theme
            cfg["language"] = st.lang
            cfg["configured"]["language"] = st.lang
            return self._send_json(cfg)
        if path in ("/api/v1/playlists", "/api/v1/playlists/smart"):
            return self._send_json({"playlists": []})
        if path == "/api/v1/history":
            return self._send_json({"items": [], "stats": {"total_plays": 0, "unique_tracks": 0, "total_duration_ms": 0}})
        if path == "/api/v1/chains":
            return self._send_json({"chains": []})
        if path == "/api/v1/receivers":
            return self._send_json({"receivers": [], "discovery": {"status": "active"}})
        if path == "/api/v1/home/roster":
            return self._send_json({"devices": [], "home_id": "G5nRxDjvrj6geg9ZGmnrTiyy1EJR26vJBO7Me1epVLs"})
        if path == "/api/v1/home/outbox":
            return self._send_json({"outbox": []})
        if path == "/api/v1/home/info":
            return self._send_json({
                "ready": True,
                "home_id": "G5nRxDjvrj6geg9ZGmnrTiyy1EJR26vJBO7Me1epVLs",
                "root_authority_public_key": "ouoAt35spZ-UNPSOa0ruoen4ASCyaCuYAXJV8HJYT7Y",
            })
        if path == "/api/v1/home/enrollments":
            return self._send_json({"enrollments": []})
        if path == "/api/v1/diagnostics":
            return self._send_json({
                "healthy": True,
                "degraded": False,
                "database": "ok",
                "workers": 2,
                "db_pool_connections": 4,
                "music_paths": ["/music"],
            })
        if path == "/api/v1/jobs":
            return self._send_json({"jobs": []})
        if path == "/api/v1/scrobble/status":
            return self._send_json({"scrobble_enabled": False, "lastfm": {"configured": False}, "listenbrainz": {"configured": False}})
        if path == "/api/v1/update/status":
            return self._send_json({"status": "up_to_date", "update_available": False, "current_version": "1.0.0-rc.4"})
        if path == "/api/v1/playback/state":
            return self._send_json({"state": "idle", "playing": False, "track_id": None, "position_ms": 0, "duration_ms": 0})
        if path == "/api/v1/playback/queue":
            return self._send_json({"items": [], "current_index": None, "queue_version": 1, "server_boot_id": "boot-fixture-001"})
        if path == "/api/v1/playback/output":
            return self._send_json({"output": None})
        if path == "/api/v1/rooms":
            return self._send_json({"rooms": []})
        return self._send_json({})

    def do_POST(self):
        parsed = urllib.parse.urlparse(self.path)
        path = parsed.path
        length = int(self.headers.get("Content-Length", "0"))
        if length > 0:
            self.rfile.read(length)
        if path == "/api/v1/library/scan":
            return self._send_json({"status": "ok", "scanned": 0 if self.state.scan_zero else 2, "saved": 0 if self.state.scan_zero else 2})
        if path == "/api/v1/home/enrollment-qr":
            return self._send_json({
                "qr_svg": DUMMY_QR_SVG,
                "protocol": "michi.home.enrollment.v1",
                "home_id": "G5nRxDjvrj6geg9ZGmnrTiyy1EJR26vJBO7Me1epVLs",
                "source_id": "02e806d1-7a27-45db-bc6a-36b4870f72b4",
                "pinned_url": "https://192.0.2.10:9443",
                "spki_sha256": "sha256/FixtureOnlyPinNotReal0000000000000000000000=",
                "expires_in_seconds": 300,
            })
        return self._send_json({"status": "ok"})


def start_server(state: FixtureState):
    handler = type("BoundHandler", (QuietHandler,), {"state": state})
    httpd = socketserver.TCPServer(("127.0.0.1", 0), handler)
    port = httpd.server_address[1]
    t = threading.Thread(target=httpd.serve_forever, daemon=True)
    t.start()
    return httpd, port


def collect_tokens_and_inventory(page):
    return page.evaluate("""() => {
        const rootStyle = getComputedStyle(document.documentElement);
        const tokenNames = [
            '--bg','--surface','--surface-2','--text','--text-2','--text-3','--text-dim',
            '--primary','--border','--border-subtle','--online','--error','--amber',
            '--sidebar-w','--right-w','--topbar-h',
            '--qh-space-1','--qh-space-2','--qh-space-3','--qh-space-4','--qh-space-5','--qh-space-6',
            '--qh-type-hero','--qh-type-section','--qh-type-heading','--qh-type-body','--qh-type-label','--qh-type-sm','--qh-type-xs',
            '--qh-radius-hero','--qh-radius-group','--qh-accent','--qh-on-accent','--qh-surface','--qh-raised','--qh-divider','--qh-control-border','--qh-focus','--qh-bottom','--qh-touch'
        ];
        const tokens = {};
        for (const t of tokenNames) tokens[t] = rootStyle.getPropertyValue(t).trim();

        const ids = Array.from(document.querySelectorAll('[id]')).map(e => e.id).sort();
        const clicks = Array.from(document.querySelectorAll('[data-qh-click]')).map(e => e.dataset.qhClick).sort();
        const sections = Array.from(document.querySelectorAll('.nav-item[data-section]')).map(e => e.dataset.section);
        const sidebarRect = document.querySelector('.sidebar')?.getBoundingClientRect();
        const topbarRect = document.querySelector('.topbar')?.getBoundingClientRect();
        const miniRect = document.querySelector('#mini-player')?.getBoundingClientRect();
        const mainRect = document.querySelector('#main-content')?.getBoundingClientRect();
        const bodyStyle = getComputedStyle(document.body);
        return {
            theme: document.documentElement.dataset.theme,
            lang: document.documentElement.lang,
            fontFamily: bodyStyle.fontFamily,
            fontSize: bodyStyle.fontSize,
            tokens,
            shellRects: {
                sidebar: sidebarRect ? {w: Math.round(sidebarRect.width), h: Math.round(sidebarRect.height)} : null,
                topbar: topbarRect ? {w: Math.round(topbarRect.width), h: Math.round(topbarRect.height)} : null,
                miniPlayer: miniRect ? {w: Math.round(miniRect.width), h: Math.round(miniRect.height)} : null,
                mainArea: mainRect ? {x: Math.round(mainRect.x), y: Math.round(mainRect.y), w: Math.round(mainRect.width), h: Math.round(mainRect.height)} : null,
            },
            domInventory: {
                idCount: ids.length,
                uniqueIdCount: new Set(ids).size,
                duplicateIds: ids.filter((id, i) => i > 0 && ids[i-1] === id),
                sections,
                qhClickCount: clicks.length,
                uniqueQhClicks: Array.from(new Set(clicks)),
            },
        };
    }""")


def measure_p01_p14(page, base_url):
    """Collect exact objective DOM/geometry measurements for P01–P14."""
    diag = {}
    # P01: sidebar-footer values truncation
    diag["P01_sidebar_footer"] = page.evaluate("""() => {
        const rows = ['#sidebar-server-id', '#sidebar-uptime', '#sidebar-db-status'];
        return rows.map(sel => {
            const el = document.querySelector(sel);
            if (!el) return {sel, missing: true};
            const r = el.getBoundingClientRect();
            return {
                sel,
                text: el.textContent,
                scrollWidth: Math.round(el.scrollWidth),
                clientWidth: Math.round(el.clientWidth),
                truncated: el.scrollWidth > el.clientWidth + 1,
                width: Math.round(r.width),
            };
        });
    }""")

    # P02: hero play-pause & mini-player play button enabled state when library empty / no track
    diag["P02_empty_play_buttons"] = page.evaluate("""() => {
        const heroBtn = document.querySelector('#page-dashboard [data-qh-click="play-pause"]');
        const miniBtn = document.querySelector('#mini-player [data-play-icon]');
        return {
            heroPlayDisabled: heroBtn ? heroBtn.disabled : null,
            miniPlayDisabled: miniBtn ? miniBtn.disabled : null,
            dashboardNowTitle: document.querySelector('#dashboard-now-title')?.textContent || '',
            setupVisible: document.querySelector('#qh-dashboard-setup') ? !document.querySelector('#qh-dashboard-setup').hidden : null,
        };
    }""")

    # P05: section heading left offset across pages
    section_lefts = {}
    for sec in ("dashboard", "library", "playlists", "scan", "michilink", "status", "settings", "chains"):
        page.locator(f'.nav-item[data-section="{sec}"]').click()
        page.wait_for_timeout(120)
        section_lefts[sec] = page.evaluate("""(s) => {
            const pg = document.getElementById('page-' + s);
            const r = pg ? pg.getBoundingClientRect() : null;
            const h = pg ? pg.querySelector('h2') : null;
            const hr = h ? h.getBoundingClientRect() : null;
            return {pageX: r ? Math.round(r.x) : null, pageW: r ? Math.round(r.width) : null, h2X: hr ? Math.round(hr.x) : null};
        }""", sec)
    diag["P05_section_alignment_1440"] = section_lefts

    # P03 & P04: library empty state icon box & duplicate scan CTA count
    page.locator('.nav-item[data-section="library"]').click()
    page.wait_for_timeout(150)
    diag["P03_library_scan_ctas"] = page.evaluate("""() => {
        const btns = Array.from(document.querySelectorAll('#page-library [data-qh-click="handle-scan"]'))
            .filter(b => b.getClientRects().length > 0);
        const primary = btns.filter(b => b.classList.contains('btn-primary'));
        return {visibleScanBtnsInLibrary: btns.length, visiblePrimaryScanBtns: primary.length};
    }""")
    diag["P04_empty_state_icon"] = page.evaluate("""() => {
        const iconWrap = document.querySelector('#library-table .empty-state .icon');
        const uiIcon = document.querySelector('#library-table .empty-state .icon .ui-icon');
        if (!iconWrap || !uiIcon) return {found: false};
        const rWrap = iconWrap.getBoundingClientRect();
        const rIcon = uiIcon.getBoundingClientRect();
        const csWrap = getComputedStyle(iconWrap);
        const csIcon = getComputedStyle(uiIcon);
        return {
            found: true,
            wrapW: Math.round(rWrap.width), wrapH: Math.round(rWrap.height), wrapFontSize: csWrap.fontSize,
            iconW: Math.round(rIcon.width), iconH: Math.round(rIcon.height),
            iconColor: csIcon.color, iconBg: csIcon.backgroundColor,
            maskImage: csIcon.maskImage || csIcon.webkitMaskImage,
        };
    }""")

    # P06: Scan page 0/0 + paths
    page.locator('.nav-item[data-section="scan"]').click()
    page.wait_for_timeout(120)
    page.locator('#page-scan .qh-scan-action').click()
    page.wait_for_timeout(200)
    diag["P06_scan_zero"] = page.evaluate("""() => ({
        scanPaths: document.querySelector('#scan-paths')?.textContent || '',
        scanResult: document.querySelector('#page-scan .qh-scan-result')?.textContent || '',
        scanState: document.querySelector('#page-scan .qh-scan-result')?.dataset?.state || '',
    })""")

    # P09 & P10 & P12: Settings scroll, theme enum leak, word-break
    page.locator('.nav-item[data-section="settings"]').click()
    page.wait_for_timeout(200)
    page.evaluate("() => { const m = document.getElementById('main-content'); if (m) m.scrollTop = 450; }")
    page.locator('.settings-rail-item[data-stab="general"]').click()
    page.wait_for_timeout(180)
    diag["P09_settings_scroll_after_tab"] = page.evaluate("""() => {
        const m = document.getElementById('main-content');
        const h = document.querySelector('#stab-general .qh-settings-heading');
        const hr = h ? h.getBoundingClientRect() : null;
        const tr = document.querySelector('.topbar')?.getBoundingClientRect();
        return {
            mainScrollTop: m ? Math.round(m.scrollTop) : null,
            headingTop: hr ? Math.round(hr.top) : null,
            topbarBottom: tr ? Math.round(tr.bottom) : null,
            headingVisibleUnderTopbar: hr && tr ? hr.top >= tr.bottom - 2 : false,
        };
    }""")
    diag["P10_theme_enum_localization"] = page.evaluate("""() => {
        const st = document.querySelector('.theme-options')?.closest('.panel-row')?.querySelector('.qh-setting-state');
        return {
            lang: document.documentElement.lang,
            themeStatusText: st ? st.textContent : '',
            leaksRawDarkOrLight: st ? /\b(dark|light|system)\b/.test(st.textContent) : false,
        };
    }""")

    # P13: Duplicate chains heading
    page.locator('.nav-item[data-section="chains"]').click()
    page.wait_for_timeout(120)
    diag["P13_chains_headings"] = page.evaluate("""() => {
        const h2 = document.querySelector('#page-chains h2')?.textContent?.trim() || '';
        const h3 = document.querySelector('#page-chains .section-header h3')?.textContent?.trim() || '';
        return {h2, h3, duplicated: h2 !== '' && h2 === h3};
    }""")

    # P14: Toast overlap with topbar
    diag["P14_toast_position"] = page.evaluate("""() => {
        if (typeof showToast === 'function') showToast('Mensaje de prueba K20', false);
        const toast = document.querySelector('#toast, .toast');
        const topbar = document.querySelector('.topbar');
        const tr = toast ? toast.getBoundingClientRect() : null;
        const br = topbar ? topbar.getBoundingClientRect() : null;
        return {
            toastTop: tr ? Math.round(tr.top) : null,
            toastBottom: tr ? Math.round(tr.bottom) : null,
            topbarBottom: br ? Math.round(br.bottom) : null,
            overlapsTopbar: tr && br ? tr.top < br.bottom : null,
        };
    }""")
    return diag


def capture_views(page, out_dir: pathlib.Path, state: FixtureState, prefix: str, viewport):
    captured = []
    out_dir.mkdir(parents=True, exist_ok=True)

    def snap(name):
        page.wait_for_timeout(120)
        p = out_dir / f"{prefix}_{name}.png"
        page.screenshot(path=str(p), full_page=False)
        captured.append(str(p.name))

    def goto_sec(sec):
        if viewport["width"] < 768:
            btn = page.locator("#mobile-menu-btn")
            if btn.get_attribute("aria-expanded") != "true":
                btn.click()
                page.wait_for_timeout(100)
        page.locator(f'.nav-item[data-section="{sec}"]').click()
        page.wait_for_timeout(180)
        page.evaluate("() => { const m = document.getElementById('main-content'); if (m) m.scrollTop = 0; }")

    # V01/V02: Dashboard empty
    goto_sec("dashboard")
    snap("V01_V02_dashboard_empty")

    # V03: Library empty
    goto_sec("library")
    snap("V03_library_empty")

    # V04: Playlists & History empty
    goto_sec("playlists")
    snap("V04_playlists_empty")

    # V05: Scan 0/0
    goto_sec("scan")
    page.locator("#page-scan .qh-scan-action").click()
    page.wait_for_timeout(180)
    snap("V05_scan_zero")

    # V07: Michi Link
    goto_sec("michilink")
    snap("V07_link")

    # V08: Status
    goto_sec("status")
    snap("V08_status")

    # V09/V10: Settings General + Advanced
    goto_sec("settings")
    if viewport["width"] >= 768:
        page.locator('.settings-rail-item[data-stab="general"]').click()
    else:
        page.select_option("#settings-rail-mobile", "general")
    page.wait_for_timeout(160)
    snap("V09_V10_settings_general")

    if viewport["width"] >= 768:
        page.locator('.settings-rail-item[data-stab="advanced"]').click()
    else:
        page.select_option("#settings-rail-mobile", "advanced")
    page.wait_for_timeout(160)
    snap("V09_settings_advanced")

    # V11: Chains
    goto_sec("chains")
    snap("V11_chains_empty")

    # V12: Toast overlay check
    page.evaluate("() => { if (typeof showToast === 'function') showToast('Operación completada K20', false); }")
    snap("V12_toast")

    # V03/V06 Populated library + mini-player
    state.populated = True
    state.playing_track = SAMPLE_TRACKS[0]
    goto_sec("library")
    page.evaluate("() => typeof loadTracks === 'function' && loadTracks()")
    page.wait_for_timeout(200)
    snap("V03_V06_library_populated")
    state.populated = False
    state.playing_track = None

    return captured


def compare_dirs(base_dir: pathlib.Path, after_dir: pathlib.Path, diff_dir: pathlib.Path):
    diff_dir.mkdir(parents=True, exist_ok=True)
    report = []
    for bp in sorted(base_dir.glob("*.png")):
        ap = after_dir / bp.name
        if not ap.is_file():
            continue
        im_b = Image.open(bp).convert("RGB")
        im_a = Image.open(ap).convert("RGB")
        if im_b.size != im_a.size:
            report.append({"file": bp.name, "error": f"size_mismatch {im_b.size} vs {im_a.size}"})
            continue
        diff = ImageChops.difference(im_b, im_a)
        px = diff.getdata()
        total = im_b.size[0] * im_b.size[1]
        changed = sum(1 for r, g, b in px if max(r, g, b) > 8)
        pct = round((changed / total) * 100.0, 4)
        # Side-by-side BEFORE | AFTER | DIFF mosaic
        w, h = im_b.size
        mosaic = Image.new("RGB", (w * 3, h + 28), (18, 20, 24))
        draw = ImageDraw.Draw(mosaic)
        draw.text((8, 6), f"BEFORE (K19): {bp.name}", fill=(220, 225, 232))
        draw.text((w + 8, 6), f"AFTER (K20): {bp.name}", fill=(120, 210, 255))
        draw.text((w * 2 + 8, 6), f"DIFF (>8/255): {pct}% ({changed} px)", fill=(255, 190, 110))
        mosaic.paste(im_b, (0, 28))
        mosaic.paste(im_a, (w, 28))
        # Amplify diff visibility x4
        amp = diff.point(lambda v: min(255, v * 4))
        mosaic.paste(amp, (w * 2, 28))
        mosaic_path = diff_dir / f"mosaic_{bp.name}"
        mosaic.save(mosaic_path)
        report.append({
            "file": bp.name,
            "size": list(im_b.size),
            "changed_pixels_gt8": changed,
            "changed_pct": pct,
            "mosaic": str(mosaic_path.name),
        })
    return report


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--mode", choices=["baseline", "after"], required=True)
    ap.add_argument("--evidence-dir", required=True)
    args = ap.parse_args()

    ev = pathlib.Path(args.evidence_dir).resolve()
    ev.mkdir(parents=True, exist_ok=True)
    img_dir = ev / ("baseline" if args.mode == "baseline" else "after")

    state = FixtureState()
    httpd, port = start_server(state)
    base_url = f"http://127.0.0.1:{port}"
    all_captured = []
    tokens_out = {}
    diagnostics = {}

    try:
        with sync_playwright() as p:
            browser = p.chromium.launch(headless=True)
            for theme in ("dark", "light"):
                for vp_name, vp in [("1440x900", {"width": 1440, "height": 900}), ("390x844", {"width": 390, "height": 844})]:
                    state.theme = theme
                    state.lang = "es"
                    state.populated = False
                    state.playing_track = None
                    ctx = browser.new_context(viewport=vp, device_scale_factor=1, service_workers="block")
                    page = ctx.new_page()
                    page.add_init_script(f"""
                        localStorage.setItem('michi_theme', '{theme}');
                        localStorage.setItem('michi_theme_manual', 'true');
                        localStorage.setItem('michi_lang', 'es');
                        localStorage.setItem('michi_lang_manual', 'true');
                    """)
                    page.goto(f"{base_url}/", wait_until="networkidle")
                    page.evaluate("() => document.fonts.ready")
                    page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'authenticated'", timeout=10000)
                    page.wait_for_timeout(250)

                    if vp_name == "1440x900":
                        tokens_out[theme] = collect_tokens_and_inventory(page)
                        if theme == "dark":
                            diagnostics = measure_p01_p14(page, base_url)
                            # Reset back to dashboard
                            page.locator('.nav-item[data-section="dashboard"]').click()
                            page.wait_for_timeout(120)

                    caps = capture_views(page, img_dir, state, f"es_{theme}_{vp_name}", vp)
                    all_captured.extend(caps)
                    ctx.close()
            browser.close()
    finally:
        httpd.shutdown()

    tok_file = ev / ("K20_TOKEN_BASELINE.json" if args.mode == "baseline" else "K20_TOKEN_AFTER.json")
    tok_file.write_text(json.dumps({"mode": args.mode, "themes": tokens_out, "diagnostics_p01_p14": diagnostics}, indent=2) + "\n")

    print(f"=== K20 VISUAL {args.mode.upper()} COMPLETE: {len(all_captured)} screenshots -> {img_dir} ===")
    print(json.dumps(diagnostics, indent=2, ensure_ascii=False))

    if args.mode == "after" and (ev / "baseline").is_dir():
        diffs = compare_dirs(ev / "baseline", ev / "after", ev / "diff")
        matrix = {
            "schema": "michi.webui.k20.visual_matrix.v1",
            "captured_count": len(all_captured),
            "comparisons": diffs,
            "diagnostics_after": diagnostics,
        }
        (ev / "K20_VISUAL_MATRIX.json").write_text(json.dumps(matrix, indent=2) + "\n")
        print(f"Generated {len(diffs)} BEFORE/AFTER/DIFF mosaics in {ev / 'diff'}")


if __name__ == "__main__":
    main()
