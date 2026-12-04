#!/usr/bin/env python3
"""
WUI-HANDOFF-02 Real-Browser Regression Suite:
  1. Early-login race condition while initial /api/auth/check is still in-flight (RED on 59b3b0c4, GREEN on 79afebf3+).
  2. Auth draft preservation on cold anonymous teardown vs strict credential wipe on logout.
  3. Real-browser verification of qhMatchMedia guard, page.contains guard, and Settings dataset.truthState.

Optional env var for RED/GREEN proof without altering Git commits:
  MICHI_TEST_OVERRIDE_APP_JS=/path/to/app.js  (serves that exact bundle via Playwright route interception)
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


def test_early_login_submit_while_auth_check_inflight(browser):
    """Submitting login while AuthSession.state === 'checking' MUST NOT drop the login or wipe credentials."""
    ctx = browser.new_context(service_workers="block")
    page = ctx.new_page()
    try:
        _attach_optional_app_js_override(page)

        check_calls = []
        login_responses = []
        release_first_check = threading.Event()

        def handle_auth_check(route):
            idx = len(check_calls)
            check_calls.append(idx)
            if idx == 0:
                # Hold initial cold-load /api/auth/check until the test has submitted the login form
                release_first_check.wait(timeout=3.0)
            route.continue_()

        page.route("**/api/auth/check*", handle_auth_check)
        page.on(
            "response",
            lambda r: login_responses.append(r.status)
            if "/api/auth/login" in r.url and r.request.method == "POST"
            else None,
        )

        page.goto(f"{SERVER_URL}/", wait_until="domcontentloaded")
        page.wait_for_function("() => typeof window.openAuthModal === 'function' && window.AuthSession")

        # Confirm we are genuinely in the pre-check window
        assert page.evaluate("() => window.AuthSession.state") == "checking"

        # Open auth modal, fill credentials, and click submit BEFORE /api/auth/check finishes
        page.locator("#auth-user-btn").click()
        expect(page.locator("#auth-overlay")).to_be_visible()
        page.fill("#auth-username", ADMIN_USERNAME)
        page.fill("#auth-password", ADMIN_PASSWORD)
        page.locator("#auth-submit-btn").click()

        # Small pause to let submitAuth() enter its checking-wait path, then release the initial check
        time.sleep(0.15)
        release_first_check.set()

        # Must complete login and transition cleanly to authenticated
        page.wait_for_function(
            "() => window.AuthSession && window.AuthSession.state === 'authenticated'",
            timeout=5000,
        )
        expect(page.locator("#auth-overlay")).to_be_hidden(timeout=5000)
        expect(page.locator("#auth-btn-label")).to_contain_text(ADMIN_USERNAME, timeout=5000)
        assert 200 in login_responses, f"Expected POST /api/auth/login -> 200, observed {login_responses}"
    finally:
        release_first_check.set()
        ctx.close()


def test_early_login_draft_preserved_on_cold_anonymous_and_cleared_on_logout(browser):
    """Cold anonymous init() preserves open auth draft while user is typing, but logout strictly clears credentials."""
    ctx = browser.new_context(service_workers="block")
    page = ctx.new_page()
    try:
        _attach_optional_app_js_override(page)

        release_check = threading.Event()
        first_check = [True]

        def handle_auth_check(route):
            if first_check[0]:
                first_check[0] = False
                release_check.wait(timeout=3.0)
            route.continue_()

        page.route("**/api/auth/check*", handle_auth_check)

        page.goto(f"{SERVER_URL}/", wait_until="domcontentloaded")
        page.wait_for_function("() => typeof window.openAuthModal === 'function' && window.AuthSession")
        assert page.evaluate("() => window.AuthSession.state") == "checking"

        # User opens login modal and begins typing before /api/auth/check resolves
        page.locator("#auth-user-btn").click()
        expect(page.locator("#auth-overlay")).to_be_visible()
        page.fill("#auth-username", ADMIN_USERNAME)
        page.fill("#auth-password", ADMIN_PASSWORD)

        # Now let initial /api/auth/check complete as anonymous (init() runs teardownProtected)
        release_check.set()
        page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'anonymous'", timeout=5000)
        page.wait_for_timeout(150)

        # Draft MUST still be intact while modal is open
        assert page.locator("#auth-username").input_value() == ADMIN_USERNAME
        assert page.locator("#auth-password").input_value() == ADMIN_PASSWORD

        # Submit now -> authenticate
        page.locator("#auth-submit-btn").click()
        expect(page.locator("#auth-overlay")).to_be_hidden(timeout=5000)
        page.wait_for_function("() => window.AuthSession.state === 'authenticated'", timeout=5000)

        # Logout MUST strictly wipe username and password fields (zero credential persistence)
        page.locator("#auth-user-btn").click()
        expect(page.locator("#auth-logout-btn")).to_be_visible()
        page.locator("#auth-logout-btn").click()
        page.wait_for_function("() => window.AuthSession.state === 'anonymous'", timeout=5000)

        assert page.locator("#auth-username").input_value() == ""
        assert page.locator("#auth-password").input_value() == ""
    finally:
        release_check.set()
        ctx.close()


def test_qh_matchmedia_guard_when_matchmedia_absent(browser):
    """Removing window.matchMedia before boot must not break shell, theme, or responsive navigation."""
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
            return {
                hasMatchMedia: typeof window.matchMedia,
                resolved,
                navOpened,
                navClosed,
            };
        }""")

        assert errors == [], f"Uncaught pageerror(s) without window.matchMedia: {errors}"
        assert result["hasMatchMedia"] == "undefined"
        assert result["resolved"] == "dark"
        assert result["navOpened"] is True
        assert result["navClosed"] is True
    finally:
        ctx.close()


def test_reevaluate_section_access_contains_guard_real_browser(browser):
    """reevaluateCurrentSectionAccess() must handle section elements lacking .contains() cleanly."""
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
        assert outcome["containsType"] == "undefined"
        assert outcome["hasGate"] is True
    finally:
        ctx.close()


def test_settings_truth_state_live_backend_and_degraded_snapshot(browser):
    """Settings controls expose dataset.truthState='known' on live backend and transition to 'unknown' when unavailable."""
    ctx = browser.new_context(service_workers="block")
    page = ctx.new_page()
    try:
        _attach_optional_app_js_override(page)
        page.goto(f"{SERVER_URL}/")
        page.wait_for_function("() => window.AuthSession && window.AuthSession.state === 'anonymous'", timeout=5000)

        # Login against real backend
        page.locator("#auth-user-btn").click()
        page.fill("#auth-username", ADMIN_USERNAME)
        page.fill("#auth-password", ADMIN_PASSWORD)
        page.locator("#auth-submit-btn").click()
        page.wait_for_function("() => window.AuthSession.state === 'authenticated'", timeout=5000)

        # Navigate to Settings and wait for live backend snapshot to render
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
        })""")
        assert live_state["remote_sync"]["truth"] == "known"
        assert live_state["remote_sync"]["val"] in ("true", "false")
        assert live_state["job_max_concurrent"]["truth"] == "known"
        assert int(live_state["job_max_concurrent"]["val"]) >= 1

        # Now simulate degraded/unavailable config snapshot from server and reload settings
        page.route(
            "**/api/v1/settings",
            lambda route: route.fulfill(
                status=200,
                content_type="application/json",
                body=json.dumps({"configured_available": False, "active": {}, "configured": {}}),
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
            };
        }""")
        assert degraded["remote_sync"] == {"truth": "unknown", "val": "", "disabled": True}
        assert degraded["job_max_concurrent"] == {"truth": "unknown", "val": "", "disabled": True}
    finally:
        ctx.close()
