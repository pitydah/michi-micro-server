#!/usr/bin/env python3
"""K22 I01: Golden capability truth parity test between WebUI JS and Mobile Kotlin policy."""

import json
import pathlib
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parents[2]
FIXTURE = ROOT / "tests" / "e2e" / "fixtures" / "k22_capability_matrix.json"
JS_MODULE = ROOT / "crates" / "michi-api" / "webui-js" / "05-live-status.js"


def mobile_reference_evaluate(info):
    """Exact mirror of Mobile ServerInfoDto.kt + ServerPinCapabilityPolicy.kt."""
    if not isinstance(info, dict):
        return "unknown"
    svc = (info.get("service") or "") if isinstance(info.get("service"), str) else ""
    auth = info.get("auth") if isinstance(info.get("auth"), dict) else {}
    strat_raw = auth.get("strategy") if isinstance(auth.get("strategy"), str) else ""
    strat = strat_raw.upper()
    if svc.lower() != "michi-micro-server" or strat not in {"SERVER_CODE", "CODE", "PIN"}:
        return "unsupported"
    features = info.get("features")
    if features is not None and not isinstance(features, dict):
        return "contract_mismatch"
    if features is None or "pair_start_v1" not in features:
        decl = "absent"
    else:
        raw = features["pair_start_v1"]
        if isinstance(raw, bool):
            decl = "enabled" if raw else "disabled"
        elif isinstance(raw, str) and raw.lower() == "true":
            decl = "enabled"
        elif isinstance(raw, str) and raw.lower() == "false":
            decl = "disabled"
        else:
            decl = "invalid"
    if decl == "disabled":
        return "unsupported"
    if decl == "invalid":
        return "contract_mismatch"
    api_ver = info.get("api_version") if isinstance(info.get("api_version"), str) else ""
    if api_ver.lower() != "v1":
        return "contract_mismatch"
    return "supported" if decl == "enabled" else "unknown"


def eval_webui_js(cases):
    js_src = JS_MODULE.read_text(encoding="utf-8")
    # Extract qhEvaluatePinCapability function cleanly in a Node VM sandbox.
    runner = r"""
const fs = require('fs');
const vm = require('vm');
const src = fs.readFileSync(process.argv[1], 'utf8');
const m = src.match(/function qhEvaluatePinCapability\s*\([\s\S]*?\n\}/);
if (!m) { console.error('qhEvaluatePinCapability not found'); process.exit(2); }
const ctx = vm.createContext({});
vm.runInContext(m[0], ctx);
const cases = JSON.parse(fs.readFileSync(process.argv[2], 'utf8')).cases;
const results = cases.map(c => ({ id: c.id, actual: ctx.qhEvaluatePinCapability(c.input), expected: c.expected }));
process.stdout.write(JSON.stringify(results));
"""
    proc = subprocess.run(
        ["node", "-e", runner, str(JS_MODULE), str(FIXTURE)],
        capture_output=True,
        text=True,
        check=True,
    )
    return json.loads(proc.stdout)


def test_k22_capability_matrix_parity():
    matrix = json.loads(FIXTURE.read_text(encoding="utf-8"))
    cases = matrix["cases"]
    assert len(cases) >= 20, f"expected >=20 capability cases, got {len(cases)}"

    js_results = eval_webui_js(cases)
    assert len(js_results) == len(cases)

    for case, js_res in zip(cases, js_results):
        cid = case["id"]
        expected = case["expected"]
        ref_val = mobile_reference_evaluate(case["input"])
        js_val = js_res["actual"]
        assert ref_val == expected, f"{cid}: mobile reference {ref_val!r} != expected {expected!r}"
        assert js_val == expected, f"{cid}: WebUI JS {js_val!r} != expected {expected!r}"
        assert js_val == ref_val, f"{cid}: WebUI JS {js_val!r} != mobile reference {ref_val!r}"


if __name__ == "__main__":
    test_k22_capability_matrix_parity()
    matrix = json.loads(FIXTURE.read_text(encoding="utf-8"))
    print(f"PASS K22 I01 capability parity: {len(matrix['cases'])}/{len(matrix['cases'])} golden cases match WebUI JS and Mobile Kotlin policy")
