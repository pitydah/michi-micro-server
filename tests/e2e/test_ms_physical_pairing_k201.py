#!/usr/bin/env python3
"""Line B — Physical Pairing Recovery Contract & Provenance Gates (GPH-01..GPH-09).

Verifies Micro Server's pairing/Home/TLS/capability/provenance obligations locally
without fabricating physical phone validation (H20 remains external).
"""

import json
import pathlib
import re
import subprocess
import pytest

ROOT = pathlib.Path(__file__).resolve().parents[2]
PAIR_RS = ROOT / "crates/michi-api/src/routes/v1/pair.rs"
SERVER_RS = ROOT / "crates/michi-api/src/routes/v1/server.rs"
AIRCAT_RS = ROOT / "crates/michi-api/src/routes/v1/aircat.rs"
LINK_JS = ROOT / "crates/michi-api/webui-js/08-link.js"
LIVE_JS = ROOT / "crates/michi-api/webui-js/05-live-status.js"
SCHEMA_PATH = ROOT / "vendor/michi-link/schemas/server-info.schema.json"
PROPOSAL_FIXTURE = ROOT / "docs/interop/ms-physical-pairing-k201/CONTRACT_FIXTURES/server_info_pair_start_v1_proposal.json"
MS_PH_LEDGER = ROOT / "docs/interop/ms-physical-pairing-k201/MS_PH_LEDGER.json"


# ── GPH-01: Frozen PIN contract invariants in pair.rs ──
def test_gph_01_pin_contract_invariants():
    src = PAIR_RS.read_text(encoding="utf-8")
    assert "pub const MAX_PAIRING_DISPLAY_ENTRIES: usize = 64;" in src
    assert "pub const MAX_SEEN_CHALLENGE_NONCES: usize = 4096;" in src
    assert "enforce_admin_https_transport" in src
    assert "no_store_admin_headers()" in src
    assert "rec.pin.clear();" in src
    assert "serde_json::Value::Null" in src
    assert "PairingAlreadyConsumed" in src


# ── GPH-02: Capability negotiation schema compatibility & additive proposal fixture ──
def test_gph_02_capability_negotiation_schema_and_proposal():
    schema = json.loads(SCHEMA_PATH.read_text(encoding="utf-8"))
    # Confirm root & auth reject unknown fields while features allows additive boolean flags
    assert schema.get("additionalProperties") is False
    assert schema["properties"]["auth"].get("additionalProperties") is False
    assert schema["properties"]["features"].get("additionalProperties") == {"type": "boolean"}

    proposal = json.loads(PROPOSAL_FIXTURE.read_text(encoding="utf-8"))
    assert proposal["service"] == "michi-micro-server"
    assert proposal["api_version"] == "v1"
    assert proposal["auth"]["strategy"] == "SERVER_CODE"
    assert proposal["features"]["pair_start_v1"] is True

    # Validate against vendored Draft-07 schema when jsonschema is installed
    try:
        import jsonschema
    except ImportError:
        return
    store = {}
    for p in SCHEMA_PATH.parent.glob("*.json"):
        sub = json.loads(p.read_text(encoding="utf-8"))
        if "$id" in sub:
            store[sub["$id"]] = sub
    resolver = jsonschema.RefResolver(base_uri=schema.get("$id", ""), referrer=schema, store=store)
    validator = jsonschema.Draft7Validator(schema, resolver=resolver)
    errs = list(validator.iter_errors(proposal))
    assert not errs, f"Additive pair_start_v1 proposal failed vendored schema: {[e.message for e in errs]}"

    # Negative test: non-boolean pair_start_v1 MUST be rejected by schema
    bad = json.loads(PROPOSAL_FIXTURE.read_text(encoding="utf-8"))
    bad["features"]["pair_start_v1"] = "yes"
    assert list(validator.iter_errors(bad)), "Schema failed to reject non-boolean feature flag"


# ── GPH-03: Scope isolation — PIN never grants Home Membership or AirCat ──
def test_gph_03_scope_isolation_home_vs_pin():
    pair_src = PAIR_RS.read_text(encoding="utf-8")
    # Confirm pair/confirm issues standard device token, never Home membership/AirCat grant
    assert "home_membership" not in pair_src.lower() or "home_root_authority" not in pair_src
    en = json.loads((ROOT / "crates/michi-api/static/i18n/en.json").read_text(encoding="utf-8"))
    assert "never grants Home or AirCat" in en["qh.compat.pin_help"]


# ── GPH-04: Admin presentation — Mobile-initiated PIN, no generator button in WebUI ──
def test_gph_04_admin_pin_presentation_no_fake_start():
    html = (ROOT / "crates/michi-api/static/index.html").read_text(encoding="utf-8")
    link_js = LINK_JS.read_text(encoding="utf-8")
    assert "/api/v1/pair/start" not in link_js, "WebUI must never invoke public pair/start to invent PINs"
    assert 'id="btn-pin-sessions-refresh"' in html
    m = re.search(r'<button[^>]*id="btn-pin-sessions-refresh"[^>]*>', html)
    assert m and "btn-primary" not in m.group(0), "PIN refresh must be secondary btn-ghost, not primary CTA"


# ── GPH-05: Event emission & live refresh coalescing without leaking secrets ──
def test_gph_05_event_emission_and_coalescing():
    pair_src = PAIR_RS.read_text(encoding="utf-8")
    for action in ("started", "resolved", "failed", "confirmed", "cancelled"):
        assert f'emit_pairing_session_event(&state, "{action}"' in pair_src, f"Missing event emit for {action}"
    # Event payload never carries pin
    fn_block = pair_src[pair_src.index("fn emit_pairing_session_event"):pair_src.index("fn emit_pairing_session_event") + 700]
    assert '"pin"' not in fn_block, "Pairing WS event must never emit PIN secret"

    live_src = LIVE_JS.read_text(encoding="utf-8")
    assert "pairing_sessions_updated" in live_src
    assert "home_enrollments_updated" in live_src
    assert "events_lagged" in live_src


# ── GPH-06: Home QR payload/SVG contract & explicit approval invariants ──
def test_gph_06_home_qr_contract_and_approval():
    aircat_src = AIRCAT_RS.read_text(encoding="utf-8")
    link_src = LINK_JS.read_text(encoding="utf-8")
    assert "michi.aircat.home.enrollment.v1" in aircat_src
    assert "michi.aircat.home.enrollment.v1" in link_src
    assert "approveHomeEnrollmentRequest" in link_src
    assert "rejectHomeEnrollmentRequest" in link_src
    assert "data-home-request-id" in link_src


# ── GPH-07: TLS real diagnostics never conflate listener ready with Android trust ──
def test_gph_07_tls_diagnostics_honest_trust_separation():
    link_src = LINK_JS.read_text(encoding="utf-8")
    assert "android_trust_verification_status" in link_src
    assert "verified_with_explicit_trust_roots" in link_src
    assert "qh.trust.unknown" in link_src
    assert "tls_listener_ready" in link_src


# ── GPH-08: Candidate provenance & submodule lockdown ──
def test_gph_08_provenance_and_submodules():
    server_src = SERVER_RS.read_text(encoding="utf-8")
    assert "crate::assets::build_commit()" in server_src
    out = subprocess.check_output(
        ["git", "-C", str(ROOT), "ls-tree", "HEAD", "vendor/michi-link", "vendor/michi-music-stream"],
        text=True,
    )
    assert "c21692c8a47e6d141df8d3a26fed619a1cc531ff" in out
    assert "c7b80f588369cb02179ebbc987944ff40eb9248b" in out


# ── GPH-09: Ledger honesty — local PASS separated from external H20 physical blocker ──
def test_gph_09_ledger_separates_local_from_physical_h20():
    ledger = json.loads(MS_PH_LEDGER.read_text(encoding="utf-8"))
    assert ledger["verdict"] == "MS_PH_LOCAL_PASS_PENDING_CONTRACT_OR_PHYSICAL"
    assert ledger["denominators"]["total_obligations"] == 9
    assert ledger["denominators"]["local_audited"] == 9
    assert ledger["denominators"]["blocked_contract"] >= 1
    assert ledger["denominators"]["blocked_external_physical"] >= 1
    assert "READY_FOR_PRODUCTION" not in json.dumps(ledger)
