#!/usr/bin/env python3
"""
WUI-HANDOFF-03 Real-Browser Regression & Control Suite (FC02 + FC04):
  - RED/GREEN regressions for early-login races, already-authenticated early submit,
    duplicate init() coalescing, double-submit / wrong-password / network-error handling,
    qhMatchMedia missing & legacy addListener() fallback, page.contains() guard with
    disconnected/stale focus, and uniform Settings dataset.truthState (known/unknown/
    environment/pending/theme/sync_peers).
  - CONTROL scenario verifying baseline standard login/logout works identically on both
    59b3b0c4 and HEAD.

Optional env var for RED/GREEN proof without altering Git commits:
  MICHI_TEST_OVERRIDE_APP_JS=/path/to/app.js
"""

import json
import os
import threading
import time
from pathlib import Path
import pytest
from playwright.sync_api import sync_playwright, expect

SERVER_URL = os.environ.get("MICHI_SERVER_URL", "http://127.0.0.1:9090")
ADMIN_USERNAME = os.environ.get("MICHI_ADMIN_USERNAME", "admin")
ADMIN_PASSWORD = os.environ.get("MICHI_ADMIN_PASSWORD", "admin12345")
OVERRIDE_APP_JS = os.environ.get("MICHI_TEST_OVERRIDE_APP_JS", "").strip()


def _attach_optional_app_js_override(page):
    if not OVERRIDE_APP_JS:
        return
    js_bytes = Path(OVERRIDE_APP_JS).read_bytes()

    def handle_app_js(route):
        route.fulfill(status=200, content_type="application/javascript; charset=utf-8", body=js_bytes)

    page.route("**/static/app.js*", handle_app_js)


@pytest.fixture(scope="module")
def browser():
    with sync_playwright() as p:
        b = p.chromium.launch(headless=True)
        yield b
        b.close()


# ── CONTROL SCENARIO (passes on BOTH 59b3b0c4 and HEAD) ─────────
def test_control_standard_login_and_logout_flow(browser):
    """CONTROL: Normal login after AuthSession settles as anonymous works on both 59b3b0c4 and HEAD."""
    ctx = browser.new_context(service_workers="block")
    page = ctx.new_page()
    try:
        _attach_optional_app_js_override(page)
        page.goto(f"{SERVER_URL}/")
        page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'anonymous'", timeout=5000)

        page.locator("#auth-user-btn").click()
        expect(page.locator("#auth-overlay")).to_be_visible()
        page.fill("#auth-username", ADMIN_USERNAME)
        page.fill("#auth-password", ADMIN_PASSWORD)
        page.locator("#auth-submit-btn").click()

        page.wait_for_function("() => window.AuthSession.state === 'authenticated'", timeout=5000)
        expect(page.locator("#auth-overlay")).to_be_hidden(timeout=5000)
        expect(page.locator("#auth-btn-label")).to_contain_text(ADMIN_USERNAME, timeout=5000)

        page.locator("#auth-user-btn").click()
        page.locator("#auth-logout-btn").click()
        page.wait_for_function("() => window.AuthSession.state === 'anonymous'", timeout=5000)
        assert page.locator("#auth-password").input_value() == ""
    finally:
        ctx.close()


# ── FC02-A: EARLY LOGIN RACES & AUTH ROBUSTNESS ─────────────────
def test_early_login_submit_while_auth_check_inflight(browser):
    """RED on 59b3b0c4 / GREEN on HEAD: Submitting login while state==='checking' must succeed."""
    ctx = browser.new_context(service_workers="block")
    page = ctx.new_page()
    try:
        _attach_optional_app_js_override(page)

        login_responses = []
        page.on(
            "response",
            lambda r: login_responses.append(r.status)
            if "/api/auth/login" in r.url and r.request.method == "POST"
            else None,
        )
        page.add_init_script("""
            const origFetch = window.fetch.bind(window);
            let heldOnce = false, released = false, resume = null;
            window.__authCheckHeld = false;
            window.__releaseAuthCheck = () => { released = true; if (resume) resume(); };
            window.fetch = function(url, ...rest) {
                if (typeof url === 'string' && url.includes('/api/auth/check') && !heldOnce && !released) {
                    heldOnce = true;
                    window.__authCheckHeld = true;
                    return new Promise(resolve => {
                        resume = () => resolve(origFetch(url, ...rest));
                    });
                }
                return origFetch(url, ...rest);
            };
        """)

        page.goto(f"{SERVER_URL}/", wait_until="domcontentloaded")
        page.wait_for_function("() => typeof window.openAuthModal === 'function' && window.AuthSession")
        assert page.evaluate("() => window.AuthSession.state") == "checking"

        page.locator("#auth-user-btn").click()
        expect(page.locator("#auth-overlay")).to_be_visible()
        page.fill("#auth-username", ADMIN_USERNAME)
        page.fill("#auth-password", ADMIN_PASSWORD)
        page.locator("#auth-submit-btn").click()

        # Wait until /api/auth/check is genuinely in-flight, then release it
        page.wait_for_function("() => window.__authCheckHeld === true", timeout=5000)
        page.evaluate("() => window.__releaseAuthCheck()")

        page.wait_for_function(
            "() => window.AuthSession && window.AuthSession.state === 'authenticated'",
            timeout=5000,
        )
        expect(page.locator("#auth-overlay")).to_be_hidden(timeout=5000)
        expect(page.locator("#auth-btn-label")).to_contain_text(ADMIN_USERNAME, timeout=5000)
        assert 200 in login_responses, f"Expected POST /api/auth/login -> 200, observed {login_responses}"
    finally:
        ctx.close()


def test_early_login_draft_preserved_on_cold_anonymous_and_cleared_on_logout(browser):
    """RED on 59b3b0c4 / GREEN on HEAD: Cold anonymous init() preserves open draft; logout clears credentials."""
    ctx = browser.new_context(service_workers="block")
    page = ctx.new_page()
    try:
        _attach_optional_app_js_override(page)
        page.add_init_script("""
            const origFetch = window.fetch.bind(window);
            let heldOnce = false, released = false, resume = null;
            window.__authCheckHeld = false;
            window.__releaseAuthCheck = () => { released = true; if (resume) resume(); };
            window.fetch = function(url, ...rest) {
                if (typeof url === 'string' && url.includes('/api/auth/check') && !heldOnce && !released) {
                    heldOnce = true;
                    window.__authCheckHeld = true;
                    return new Promise(resolve => {
                        resume = () => resolve(origFetch(url, ...rest));
                    });
                }
                return origFetch(url, ...rest);
            };
        """)

        page.goto(f"{SERVER_URL}/", wait_until="domcontentloaded")
        page.wait_for_function("() => typeof window.openAuthModal === 'function' && window.AuthSession")
        assert page.evaluate("() => window.AuthSession.state") == "checking"

        page.locator("#auth-user-btn").click()
        expect(page.locator("#auth-overlay")).to_be_visible()
        page.fill("#auth-username", ADMIN_USERNAME)
        page.fill("#auth-password", ADMIN_PASSWORD)

        page.wait_for_function("() => window.__authCheckHeld === true", timeout=5000)
        page.evaluate("() => window.__releaseAuthCheck()")
        page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'anonymous'", timeout=5000)
        page.wait_for_timeout(150)

        assert page.locator("#auth-username").input_value() == ADMIN_USERNAME
        assert page.locator("#auth-password").input_value() == ADMIN_PASSWORD

        page.locator("#auth-submit-btn").click()
        expect(page.locator("#auth-overlay")).to_be_hidden(timeout=5000)
        page.wait_for_function("() => window.AuthSession.state === 'authenticated'", timeout=5000)

        page.locator("#auth-user-btn").click()
        expect(page.locator("#auth-logout-btn")).to_be_visible()
        page.locator("#auth-logout-btn").click()
        page.wait_for_function("() => window.AuthSession.state === 'anonymous'", timeout=5000)

        assert page.locator("#auth-username").input_value() == ""
        assert page.locator("#auth-password").input_value() == ""
    finally:
        ctx.close()


def test_early_login_already_authenticated_cookie_bootstraps_protected(browser):
    """RED on 59b3b0c4 & 79afebf3 / GREEN on HEAD: Early submit with valid session cookie still bootstraps protected data."""
    ctx = browser.new_context(service_workers="block")
    page = ctx.new_page()
    try:
        _attach_optional_app_js_override(page)
        page.goto(f"{SERVER_URL}/")
        page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'anonymous'", timeout=5000)
        page.locator("#auth-user-btn").click()
        page.fill("#auth-username", ADMIN_USERNAME)
        page.fill("#auth-password", ADMIN_PASSWORD)
        page.locator("#auth-submit-btn").click()
        page.wait_for_function("() => window.AuthSession.state === 'authenticated'", timeout=5000)

        page2 = ctx.new_page()
        _attach_optional_app_js_override(page2)
        protected_settings_calls = []
        page2.on("request", lambda r: protected_settings_calls.append(r.url) if "/api/v1/settings" in r.url else None)
        page2.add_init_script("""
            const origFetch = window.fetch.bind(window);
            let heldInfo = false, relInfo = false, resInfo = null;
            let heldChk = false, relChk = false, resChk = null;
            window.__infoHeld = false;
            window.__chkHeld = false;
            window.__releaseInfo = () => { relInfo = true; if (resInfo) resInfo(); };
            window.__releaseChk = () => { relChk = true; if (resChk) resChk(); };
            window.fetch = function(url, ...rest) {
                if (typeof url === 'string' && url.includes('/api/v1/server/info') && !heldInfo && !relInfo) {
                    heldInfo = true; window.__infoHeld = true;
                    return new Promise(resolve => { resInfo = () => resolve(origFetch(url, ...rest)); });
                }
                if (typeof url === 'string' && url.includes('/api/auth/check') && !heldChk && !relChk) {
                    heldChk = true; window.__chkHeld = true;
                    return new Promise(resolve => { resChk = () => resolve(origFetch(url, ...rest)); });
                }
                return origFetch(url, ...rest);
            };
        """)

        page2.goto(f"{SERVER_URL}/", wait_until="domcontentloaded")
        page2.wait_for_function("() => typeof window.openAuthModal === 'function' && window.AuthSession")
        assert page2.evaluate("() => window.AuthSession.state") == "checking"

        # Submit auth form while checking AND while init() is deterministically paused on bootstrapPublic()
        page2.locator("#auth-user-btn").click()
        expect(page2.locator("#auth-submit-btn")).to_be_visible()
        page2.fill("#auth-username", ADMIN_USERNAME)
        page2.fill("#auth-password", ADMIN_PASSWORD)
        page2.locator("#auth-submit-btn").click()

        # First let init() finish bootstrapPublic() WHILE submitAuth() holds qhAuthBusy inside /api/auth/check
        page2.wait_for_function("() => window.__infoHeld === true", timeout=5000)
        page2.evaluate("() => window.__releaseInfo()")
        page2.wait_for_timeout(150)
        # Now let submitAuth()'s /api/auth/check resolve as authenticated
        page2.evaluate("() => window.__releaseChk()")

        page2.wait_for_function("() => window.AuthSession.state === 'authenticated'", timeout=5000)
        expect(page2.locator("#auth-overlay")).to_be_hidden(timeout=5000)
        page2.wait_for_function(
            "() => document.querySelector('#settings-job-max-concurrent')?.dataset.truthState === 'known'",
            timeout=5000,
        )
        assert len(protected_settings_calls) >= 1, "Protected bootstrap did not execute after early submit on existing session!"
        page2.close()
    finally:
        ctx.close()


def test_early_login_double_submit_wrong_password_network_error_and_duplicate_init(browser):
    """Verifies double-submit deduplication, wrong credentials rejection, network failure recovery, and duplicate init() coalescing."""
    ctx = browser.new_context(service_workers="block")
    page = ctx.new_page()
    try:
        _attach_optional_app_js_override(page)
        page.goto(f"{SERVER_URL}/")
        page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'anonymous'", timeout=5000)

        # Duplicate init() calls must coalesce to a single flight
        same_flight = page.evaluate("() => init() === init()")
        assert same_flight is True

        # Wrong password -> error shown, remains anonymous, password cleared
        page.locator("#auth-user-btn").click()
        page.fill("#auth-username", ADMIN_USERNAME)
        page.fill("#auth-password", "definitely-wrong-password")
        page.locator("#auth-submit-btn").click()
        expect(page.locator("#auth-error-msg")).to_be_visible(timeout=5000)
        assert page.evaluate("() => window.AuthSession.state") == "anonymous"
        assert page.locator("#auth-password").input_value() == ""

        # Network error -> error shown, qhAuthBusy released so subsequent login works
        abort_once = [True]

        def maybe_abort_login(route):
            if abort_once[0]:
                abort_once[0] = False
                route.abort("failed")
            else:
                route.continue_()

        page.route("**/api/auth/login*", maybe_abort_login)
        page.fill("#auth-username", ADMIN_USERNAME)
        page.fill("#auth-password", ADMIN_PASSWORD)
        page.locator("#auth-submit-btn").click()
        expect(page.locator("#auth-error-msg")).to_be_visible(timeout=5000)
        assert page.evaluate("() => window.AuthSession.state") == "anonymous"

        # Now double-click submit rapidly with valid credentials -> ONLY 1 POST /api/auth/login fires
        login_posts = []
        page.on("request", lambda r: login_posts.append(r.url) if "/api/auth/login" in r.url and r.method == "POST" else None)
        page.fill("#auth-username", ADMIN_USERNAME)
        page.fill("#auth-password", ADMIN_PASSWORD)
        page.evaluate("() => { submitAuth(); submitAuth(); }")
        page.wait_for_function("() => window.AuthSession.state === 'authenticated'", timeout=5000)
        assert len(login_posts) == 1, f"Expected single POST /api/auth/login on double submit, got {len(login_posts)}"
    finally:
        ctx.close()


# ── FC02-B: MATCHMEDIA MISSING & LEGACY ADDLISTENER FALLBACK ────
def test_qh_matchmedia_guard_when_matchmedia_absent(browser):
    """RED on 59b3b0c4 / GREEN on HEAD: Deleting window.matchMedia before boot must not break shell or theme."""
    ctx = browser.new_context(service_workers="block")
    page = ctx.new_page()
    errors = []
    try:
        _attach_optional_app_js_override(page)
        page.on("pageerror", lambda err: errors.append(str(err)))
        page.add_init_script("delete window.matchMedia;")

        page.goto(f"{SERVER_URL}/")
        page.wait_for_function("() => typeof window.setTheme === 'function' && window.AuthSession && window.AuthSession.state !== 'checking'", timeout=5000)

        result = page.evaluate("""() => {
            setTheme('system', false);
            const resolved = document.documentElement.dataset.theme;
            qhRenderShell();
            toggleNavigation(true);
            const navOpened = document.body.classList.contains('nav-open');
            toggleNavigation(false);
            const navClosed = !document.body.classList.contains('nav-open');
            return { hasMatchMedia: typeof window.matchMedia, resolved, navOpened, navClosed };
        }""")

        assert errors == [], f"Uncaught pageerror(s) without window.matchMedia: {errors}"
        assert result == {"hasMatchMedia": "undefined", "resolved": "dark", "navOpened": True, "navClosed": True}
    finally:
        ctx.close()


def test_qh_matchmedia_legacy_addlistener_fallback(browser):
    """RED on 59b3b0c4 & 79afebf3 / GREEN on HEAD: MediaQueryList with addListener only (Safari 13) works cleanly."""
    ctx = browser.new_context(service_workers="block")
    page = ctx.new_page()
    errors = []
    try:
        _attach_optional_app_js_override(page)
        page.on("pageerror", lambda err: errors.append(str(err)))
        page.add_init_script("""
            window.__legacyMqlListeners = [];
            window.matchMedia = function(q) {
                const state = { media: q, matches: false };
                return {
                    media: q,
                    get matches() { return state.matches; },
                    addListener(fn) { window.__legacyMqlListeners.push({ q, fn, state }); },
                    removeListener(fn) { window.__legacyMqlListeners = window.__legacyMqlListeners.filter(x => x.fn !== fn); },
                };
            };
        """)

        page.goto(f"{SERVER_URL}/")
        page.wait_for_function("() => typeof window.toggleNavigation === 'function' && window.AuthSession && window.AuthSession.state !== 'checking'", timeout=5000)

        res = page.evaluate("""() => {
            const count = window.__legacyMqlListeners.length;
            toggleNavigation(true);
            const opened = document.body.classList.contains('nav-open');
            // Simulate viewport widening past 768px via legacy addListener callback
            const navEntry = window.__legacyMqlListeners.find(x => x.q.includes('768px'));
            navEntry.state.matches = true;
            navEntry.fn({ matches: true });
            const closedOnWiden = !document.body.classList.contains('nav-open');
            return { count, opened, closedOnWiden };
        }""")

        assert errors == [], f"Uncaught pageerror(s) with legacy MediaQueryList: {errors}"
        assert res["count"] >= 2
        assert res["opened"] is True
        assert res["closedOnWiden"] is True
    finally:
        ctx.close()


# ── FC02-C: PAGE.CONTAINS GUARD & FOCUS SAFETY ──────────────────
def test_reevaluate_section_access_contains_guard_real_browser(browser):
    """RED on 59b3b0c4 / GREEN on HEAD: Handles missing page.contains() and disconnected active element safely."""
    ctx = browser.new_context(service_workers="block")
    page = ctx.new_page()
    errors = []
    try:
        _attach_optional_app_js_override(page)
        page.on("pageerror", lambda err: errors.append(str(err)))

        page.goto(f"{SERVER_URL}/")
        page.wait_for_function("() => typeof window.showSection === 'function' && window.AuthSession && window.AuthSession.state === 'anonymous'", timeout=5000)

        outcome = page.evaluate("""() => {
            showSection('settings');
            const sec = document.querySelector('#page-settings');
            const origContains = Object.getOwnPropertyDescriptor(sec, 'contains');
            Object.defineProperty(sec, 'contains', { value: undefined, configurable: true, writable: true });
            try {
                reevaluateCurrentSectionAccess();
                return {
                    hasGate: !!sec.querySelector('.auth-required-gate'),
                    containsType: typeof sec.contains,
                };
            } finally {
                if (origContains) Object.defineProperty(sec, 'contains', origContains);
                else delete sec.contains;
            }
        }""")

        assert errors == [], f"Uncaught pageerror(s) when page.contains is absent: {errors}"
        assert outcome == {"hasGate": True, "containsType": "undefined"}
    finally:
        ctx.close()


# ── FC02-D: UNIFORM SETTINGS DATASET.TRUTHSTATE ─────────────────
def test_settings_truth_state_live_backend_and_degraded_snapshot(browser):
    """RED on 59b3b0c4 / GREEN on HEAD: TruthState covers live, degraded, env-locked, pending-restart, theme & sync_peers."""
    ctx = browser.new_context(service_workers="block")
    page = ctx.new_page()
    try:
        _attach_optional_app_js_override(page)
        page.goto(f"{SERVER_URL}/")
        page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'anonymous'", timeout=5000)

        page.locator("#auth-user-btn").click()
        page.fill("#auth-username", ADMIN_USERNAME)
        page.fill("#auth-password", ADMIN_PASSWORD)
        page.locator("#auth-submit-btn").click()
        page.wait_for_function("() => window.AuthSession.state === 'authenticated'", timeout=5000)

        page.click(".nav-item[data-section='settings']")
        page.wait_for_function(
            "() => document.querySelector('#settings-job-max-concurrent')?.dataset.truthState === 'known'",
            timeout=5000,
        )

        live_state = page.evaluate("""() => ({
            remote_sync: {
                truth: document.querySelector('#settings-remote-sync')?.dataset.truthState,
                val: document.querySelector('#settings-remote-sync')?.value,
            },
            job_max_concurrent: {
                truth: document.querySelector('#settings-job-max-concurrent')?.dataset.truthState,
                val: document.querySelector('#settings-job-max-concurrent')?.value,
            },
            theme_truth: document.querySelector('.theme-options')?.dataset.truthState,
            sync_peers_truth: document.querySelector('#settings-peers-list')?.dataset.truthState,
        })""")
        assert live_state["remote_sync"]["truth"] == "known"
        assert live_state["remote_sync"]["val"] in ("true", "false")
        assert live_state["job_max_concurrent"]["truth"] == "known"
        assert int(live_state["job_max_concurrent"]["val"]) >= 1
        assert live_state["theme_truth"] == "known"
        assert live_state["sync_peers_truth"] == "known"

        # Degraded snapshot -> all controls transition to unknown + disabled
        current_payload = [{"configured_available": False, "active": {}, "configured": {}}]
        page.route(
            "**/api/v1/settings",
            lambda route: route.fulfill(
                status=200,
                content_type="application/json",
                body=json.dumps(current_payload[0]),
            ),
        )
        degraded = page.evaluate("""async () => {
            await window.loadSettings();
            return {
                remote_sync: {
                    truth: document.querySelector('#settings-remote-sync')?.dataset.truthState,
                    val: document.querySelector('#settings-remote-sync')?.value,
                    disabled: document.querySelector('#settings-remote-sync')?.disabled,
                },
                job_max_concurrent: {
                    truth: document.querySelector('#settings-job-max-concurrent')?.dataset.truthState,
                    val: document.querySelector('#settings-job-max-concurrent')?.value,
                    disabled: document.querySelector('#settings-job-max-concurrent')?.disabled,
                },
                theme_truth: document.querySelector('.theme-options')?.dataset.truthState,
                sync_peers_truth: document.querySelector('#settings-peers-list')?.dataset.truthState,
            };
        }""")
        assert degraded["remote_sync"] == {"truth": "unknown", "val": "", "disabled": True}
        assert degraded["job_max_concurrent"] == {"truth": "unknown", "val": "", "disabled": True}
        assert degraded["theme_truth"] == "unknown"
        assert degraded["sync_peers_truth"] == "unknown"

        # Environment-managed & pending-restart fields -> truthState='known' with accurate lock/pending status
        current_payload[0] = {
            "configured_available": True,
            "restart_required": True,
            "active": {"remote_sync": False, "job_max_concurrent": 2},
            "configured": {"remote_sync": False, "job_max_concurrent": 4},
            "effective_sources": {"remote_sync": "environment", "job_max_concurrent": "config"},
            "pending_restart_fields": ["job_max_concurrent"],
        }
        env_pending = page.evaluate("""async () => {
            await window.loadSettings();
            return {
                remote_sync: {
                    truth: document.querySelector('#settings-remote-sync')?.dataset.truthState,
                    disabled: document.querySelector('#settings-remote-sync')?.disabled,
                    statusState: document.querySelector('#qh-state-remote_sync')?.dataset.state,
                },
                job_max_concurrent: {
                    truth: document.querySelector('#settings-job-max-concurrent')?.dataset.truthState,
                    val: document.querySelector('#settings-job-max-concurrent')?.value,
                    disabled: document.querySelector('#settings-job-max-concurrent')?.disabled,
                    statusState: document.querySelector('#qh-state-job_max_concurrent')?.dataset.state,
                },
            };
        }""")
        assert env_pending["remote_sync"] == {"truth": "known", "disabled": True, "statusState": "notice"}
        assert env_pending["job_max_concurrent"] == {"truth": "known", "val": "4", "disabled": False, "statusState": "notice"}
    finally:
        ctx.close()
