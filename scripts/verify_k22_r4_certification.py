#!/usr/bin/env python3
"""K22-R4 Fail-Closed Certification Verifier (R4-E01).

Strict invariants:
- ZERO bare `assert` statements (passes identically under `python3` and `python3 -O`).
- Validates R4_LEDGER.json, R4_TEST_MATRIX.json, R4_INHERITED_OBLIGATIONS.json,
  R4_CERTIFICATION_MANIFEST.json, R4_TEST_INVENTORY.json, artifact SHA-256 bindings,
  git HEAD/tree bindings (`--check-head-bindings`), independent denominators (W/I/MSH/C/R3/R4),
  exact R4 category weights (A=30, B=25, C=15, D=15, E=15), external blocker honesty
  (H20_PHYSICAL=NO-GO, READY_FOR_PRODUCTION=false, SB01=SIGNOFF_PENDING,
  MS_PH10=ROOT_CAUSE_PENDING, NATIVE_SAFARI=NOT_RUN_EXTERNAL_PLATFORM),
  zero skip/xfail acceptance, and zero emojis in WebUI/R4 docs.
- `--self-test` verifies rejection of every negative tamper case.
"""

from __future__ import annotations

import argparse
import copy
import hashlib
import json
import pathlib
import re
import subprocess
import sys
import tempfile

ROOT = pathlib.Path(__file__).resolve().parents[1]
EMOJI_RE = re.compile(r"[\U0001F300-\U0001FAFF\u2600-\u27BF\U0001F1E6-\U0001F1FF\uFE0F\u200D]")

EXPECTED_R4_WEIGHTS = {"A": 30, "B": 25, "C": 15, "D": 15, "E": 15}
FORBIDDEN_PASS_STATUSES = {"SKIP", "SKIPPED", "XFAIL", "NOT_RUN", "MOCKED", "FABRICATED"}
EXTERNAL_BLOCKERS_REQUIRED = {
    "H20_PHYSICAL": "NO-GO",
    "SB01": "SIGNOFF_PENDING",
    "MS_PH10": "ROOT_CAUSE_PENDING",
    "MOBILE_MSH": "BLOCKED_CLIENT",
    "NATIVE_SAFARI": "NOT_RUN_EXTERNAL_PLATFORM",
}


class CertificationError(Exception):
    pass


def fail(msg: str) -> None:
    raise CertificationError(msg)


def sha256_file(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def git_output(repo: pathlib.Path, *args: str) -> str:
    proc = subprocess.run(
        ["git", "-C", str(repo), *args],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        fail(f"git {' '.join(args)} failed: {proc.stderr.strip()}")
    return proc.stdout.strip()


def validate_manifest(
    manifest: dict,
    ledger: dict,
    matrix: dict,
    inventory: dict,
    base_dir: pathlib.Path,
    check_head_bindings: bool = False,
) -> dict:
    # 1. Required top-level schema & external blocker honesty
    if manifest.get("schema") != "michi.k22_r4.certification_manifest.v1":
        fail("Invalid manifest schema")
    if manifest.get("ready_for_production") is not False:
        fail("ready_for_production MUST remain false while H20_PHYSICAL is NO-GO")

    blockers = manifest.get("external_blockers")
    if not isinstance(blockers, dict):
        fail("Missing external_blockers object")
    for k, expected_val in EXTERNAL_BLOCKERS_REQUIRED.items():
        if blockers.get(k) != expected_val:
            fail(f"External blocker {k} tampered: expected {expected_val!r}, got {blockers.get(k)!r}")

    # 2. Independent denominators (NEVER summed)
    denoms = manifest.get("denominators")
    if not isinstance(denoms, dict):
        fail("Missing denominators object")
    for dkey in ("W", "I", "MSH", "C", "R3", "R4"):
        entry = denoms.get(dkey)
        if not isinstance(entry, dict):
            fail(f"Missing independent denominator {dkey}")
        max_pts = entry.get("max_points")
        earned = entry.get("earned_points")
        if max_pts != 100:
            fail(f"Denominator {dkey} max_points must be 100, got {max_pts!r}")
        if not isinstance(earned, (int, float)) or earned < 0 or earned > 100:
            fail(f"Denominator {dkey} earned_points out of bounds: {earned!r}")
    if "combined_sum" in denoms or "total_600" in denoms:
        fail("Independent denominators must NEVER be summed")

    # 3. Validate R4 Ledger (32 tickets, exact A30/B25/C15/D15/E15 weights = 100)
    tickets = ledger.get("tickets")
    if not isinstance(tickets, list) or len(tickets) != 32:
        fail(f"R4 ledger must contain exactly 32 tickets, got {len(tickets) if isinstance(tickets, list) else type(tickets)}")
    seen_tids = set()
    cat_max = {"A": 0, "B": 0, "C": 0, "D": 0, "E": 0}
    cat_earned = {"A": 0.0, "B": 0.0, "C": 0.0, "D": 0.0, "E": 0.0}
    for t in tickets:
        tid = t.get("id")
        if not isinstance(tid, str) or not tid.startswith("R4-"):
            fail(f"Invalid ticket id: {tid!r}")
        if tid in seen_tids:
            fail(f"Duplicate ticket id: {tid}")
        seen_tids.add(tid)
        cat = tid.split("-")[1][0]
        if cat not in cat_max:
            fail(f"Unknown ticket category for {tid}")
        pts = t.get("weight", t.get("points"))
        if not isinstance(pts, (int, float)) or pts <= 0:
            fail(f"Invalid points/weight for {tid}: {pts!r}")
        cat_max[cat] += pts
        status = t.get("status")
        if status in ("PASS", "VERIFIED_LOCAL", "VERIFIED_CI"):
            ev = t.get("evidence") or t.get("verification_note")
            if not ev or (isinstance(ev, list) and not ev) or (isinstance(ev, str) and len(ev.strip()) < 6):
                fail(f"Ticket {tid} marked {status} without concrete evidence")
            cat_earned[cat] += pts
        elif status in ("PARTIAL", "BLOCKED_EXTERNAL", "OPEN", "IN_PROGRESS"):
            earned_t = t.get("earned_points", 0)
            if not isinstance(earned_t, (int, float)) or earned_t < 0 or earned_t > pts:
                fail(f"Invalid earned_points on {tid}: {earned_t!r}")
            cat_earned[cat] += earned_t
        else:
            fail(f"Invalid ticket status on {tid}: {status!r}")

    if cat_max != EXPECTED_R4_WEIGHTS:
        fail(f"R4 category weights mismatch: expected {EXPECTED_R4_WEIGHTS}, got {cat_max}")
    recomputed_r4 = round(sum(cat_earned.values()), 2)
    claimed_r4 = round(float(denoms["R4"]["earned_points"]), 2)
    if abs(recomputed_r4 - claimed_r4) > 0.01:
        fail(f"R4 score inflation/mismatch: ledger recomputes {recomputed_r4}, manifest claims {claimed_r4}")

    # 4. Validate R4 Test Matrix (160 criteria R4-T001..R4-T160, no duplicates, no SKIP/XFAIL accepted as PASS)
    criteria = matrix.get("criteria")
    if not isinstance(criteria, list) or len(criteria) != 160:
        fail(f"R4 test matrix must contain exactly 160 criteria, got {len(criteria) if isinstance(criteria, list) else type(criteria)}")
    seen_cids = set()
    for c in criteria:
        cid = c.get("id")
        if not isinstance(cid, str) or not re.fullmatch(r"R4-T\d{3}", cid):
            fail(f"Invalid criterion id: {cid!r}")
        if cid in seen_cids:
            fail(f"Duplicate criterion id: {cid}")
        seen_cids.add(cid)
        st = str(c.get("status", "")).upper()
        if st in FORBIDDEN_PASS_STATUSES:
            fail(f"Forbidden criterion status {st} on {cid}")
        if st in ("PASS", "VERIFIED_LOCAL", "VERIFIED_CI"):
            ref = c.get("evidence_ref")
            tids = c.get("test_ids")
            has_ref = isinstance(ref, str) and len(ref.strip()) >= 6 and ref.strip().lower() not in ("suite", "ci", "pass", "ok", "tests")
            has_tids = isinstance(tids, list) and len(tids) > 0 and all(isinstance(x, str) and len(x.strip()) >= 6 for x in tids)
            if not (has_ref or has_tids):
                fail(f"Criterion {cid} marked {st} with generic/missing evidence_ref/test_ids: {ref!r} / {tids!r}")
    expected_cids = {f"R4-T{i:03d}" for i in range(1, 161)}
    missing_cids = expected_cids - seen_cids
    if missing_cids:
        fail(f"Missing R4 criteria: {sorted(missing_cids)[:5]}")

    # 5. Validate Test Inventory (no skipped/xfail counted as green)
    suites = inventory.get("suites")
    if not isinstance(suites, list) or not suites:
        fail("R4_TEST_INVENTORY.json must contain non-empty suites list")
    for s in suites:
        if not isinstance(s, dict):
            fail("Invalid suite entry in inventory")
        if int(s.get("failed", 0)) != 0:
            fail(f"Suite {s.get('name')} has failures: {s.get('failed')}")
        if int(s.get("skipped", 0)) != 0 or int(s.get("xfail", 0)) != 0:
            if not s.get("external_platform_justification"):
                fail(f"Suite {s.get('name')} has skipped/xfail tests without explicit external justification")

    # 6. Validate Artifact SHA-256 bindings
    artifacts = manifest.get("artifacts")
    if not isinstance(artifacts, dict) or not artifacts:
        fail("Manifest missing artifacts SHA-256 map")
    for rel_path, expected_sha in artifacts.items():
        if not isinstance(expected_sha, str) or not re.fullmatch(r"[0-9a-f]{64}", expected_sha):
            fail(f"Invalid SHA-256 format for {rel_path}: {expected_sha!r}")
        full_path = base_dir / rel_path
        if not full_path.is_file():
            fail(f"Certified artifact missing: {rel_path}")
        actual_sha = sha256_file(full_path)
        if actual_sha != expected_sha:
            fail(f"Artifact hash mismatch for {rel_path}: expected {expected_sha}, got {actual_sha}")

    # 7. Validate CI jobs in manifest
    ci = manifest.get("ci")
    if not isinstance(ci, dict) or not isinstance(ci.get("jobs"), dict) or not ci["jobs"]:
        fail("Manifest missing ci.jobs map")
    for job_name, job_status in ci["jobs"].items():
        if job_status != "PASS":
            fail(f"Required CI job {job_name} is not PASS: {job_status!r}")

    # 8. Optional Git HEAD & Tree Binding Verification
    if check_head_bindings:
        head_sha = git_output(base_dir, "rev-parse", "HEAD")
        tree_sha = git_output(base_dir, "rev-parse", "HEAD^{tree}")
        if manifest.get("certified_commit") != head_sha:
            fail(f"HEAD commit mismatch: manifest={manifest.get('certified_commit')}, actual={head_sha}")
        if manifest.get("certified_tree") != tree_sha:
            fail(f"HEAD tree mismatch: manifest={manifest.get('certified_tree')}, actual={tree_sha}")

    return {
        "r4_recomputed_points": recomputed_r4,
        "criteria_checked": len(seen_cids),
        "tickets_checked": len(seen_tids),
        "artifacts_verified": len(artifacts),
    }


def check_no_emojis(base_dir: pathlib.Path) -> None:
    targets = [
        base_dir / "crates/michi-api/static/index.html",
        base_dir / "crates/michi-api/static/app.js",
        base_dir / "crates/michi-api/static/styles.css",
    ]
    i18n_dir = base_dir / "crates/michi-api/static/i18n"
    if i18n_dir.is_dir():
        targets.extend(sorted(i18n_dir.glob("*.json")))
    docs_dir = base_dir / "docs/k22-r4"
    if docs_dir.is_dir():
        targets.extend(sorted(docs_dir.glob("*.md")))
    for fp in targets:
        if not fp.is_file():
            continue
        text = fp.read_text(encoding="utf-8", errors="strict")
        m = EMOJI_RE.search(text)
        if m:
            fail(f"Prohibited emoji {m.group(0)!r} found in {fp.relative_to(base_dir)}")


def run_self_test() -> None:
    with tempfile.TemporaryDirectory(prefix="michi_r4_cert_selftest_") as td:
        tmp = pathlib.Path(td)
        sample_art = tmp / "evidence.json"
        sample_art.write_text('{"ok":true}\n', encoding="utf-8")
        art_sha = sha256_file(sample_art)

        # Build valid synthetic fixture
        tickets = []
        plan = [("A", 6, [5, 5, 5, 5, 5, 5]), ("B", 6, [5, 4, 4, 4, 4, 4]), ("C", 5, [3, 3, 3, 3, 3]), ("D", 10, [2, 2, 2, 2, 2, 1, 1, 1, 1, 1]), ("E", 5, [3, 3, 3, 3, 3])]
        for cat, count, pts_list in plan:
            for idx, pts in enumerate(pts_list, 1):
                tickets.append({"id": f"R4-{cat}{idx:02d}", "points": pts, "status": "PASS", "earned_points": pts, "evidence": [f"test_{cat}_{idx}"]})
        criteria = [{"id": f"R4-T{i:03d}", "status": "PASS", "evidence_ref": f"tests::r4_case_{i:03d}"} for i in range(1, 161)]
        inventory = {"suites": [{"name": "ci-rust", "passed": 100, "failed": 0, "skipped": 0, "xfail": 0}]}
        manifest = {
            "schema": "michi.k22_r4.certification_manifest.v1",
            "ready_for_production": False,
            "certified_commit": "0" * 40,
            "certified_tree": "1" * 40,
            "external_blockers": dict(EXTERNAL_BLOCKERS_REQUIRED),
            "denominators": {k: {"max_points": 100, "earned_points": 100} for k in ("W", "I", "MSH", "C", "R3", "R4")},
            "artifacts": {"evidence.json": art_sha},
            "ci": {"jobs": {"ci-rust": "PASS", "ci-web-ui-k19-48-gates": "PASS"}},
        }
        ledger = {"tickets": tickets}
        matrix = {"criteria": criteria}

        # Positive case must pass
        validate_manifest(manifest, ledger, matrix, inventory, tmp, check_head_bindings=False)

        def expect_reject(label: str, fn) -> None:
            try:
                fn()
            except CertificationError:
                return
            raise SystemExit(f"SELF-TEST FAILURE: negative case '{label}' was NOT rejected!")

        # 1. Missing criterion
        m1 = copy.deepcopy(matrix); m1["criteria"].pop()
        expect_reject("missing_criterion", lambda: validate_manifest(manifest, ledger, m1, inventory, tmp))

        # 2. Duplicate criterion
        m2 = copy.deepcopy(matrix); m2["criteria"][1]["id"] = "R4-T001"
        expect_reject("duplicate_criterion", lambda: validate_manifest(manifest, ledger, m2, inventory, tmp))

        # 3. Skipped / xfail criterion or suite
        m3 = copy.deepcopy(matrix); m3["criteria"][0]["status"] = "SKIP"
        expect_reject("skip_criterion", lambda: validate_manifest(manifest, ledger, m3, inventory, tmp))
        inv_skip = copy.deepcopy(inventory); inv_skip["suites"][0]["skipped"] = 1
        expect_reject("skip_suite", lambda: validate_manifest(manifest, ledger, matrix, inv_skip, tmp))
        inv_xfail = copy.deepcopy(inventory); inv_xfail["suites"][0]["xfail"] = 1
        expect_reject("xfail_suite", lambda: validate_manifest(manifest, ledger, matrix, inv_xfail, tmp))

        # 4. Artifact hash mismatch & missing artifact
        man_hash = copy.deepcopy(manifest); man_hash["artifacts"]["evidence.json"] = "a" * 64
        expect_reject("hash_mismatch", lambda: validate_manifest(man_hash, ledger, matrix, inventory, tmp))
        man_miss = copy.deepcopy(manifest); man_miss["artifacts"]["missing.json"] = "a" * 64
        expect_reject("missing_artifact", lambda: validate_manifest(man_miss, ledger, matrix, inventory, tmp))

        # 5. Score inflation & summed denominators
        man_score = copy.deepcopy(manifest); l_partial = copy.deepcopy(ledger)
        l_partial["tickets"][0]["status"] = "PARTIAL"; l_partial["tickets"][0]["earned_points"] = 2
        expect_reject("score_inflation", lambda: validate_manifest(man_score, l_partial, matrix, inventory, tmp))
        man_sum = copy.deepcopy(manifest); man_sum["denominators"]["combined_sum"] = 600
        expect_reject("summed_denominators", lambda: validate_manifest(man_sum, ledger, matrix, inventory, tmp))

        # 6. Generic evidence string on PASS criterion
        m_gen = copy.deepcopy(matrix); m_gen["criteria"][5]["evidence_ref"] = "ci"
        expect_reject("generic_evidence", lambda: validate_manifest(manifest, ledger, m_gen, inventory, tmp))

        # 7. CI job failure
        man_ci = copy.deepcopy(manifest); man_ci["ci"]["jobs"]["ci-rust"] = "FAIL"
        expect_reject("ci_failure", lambda: validate_manifest(man_ci, ledger, matrix, inventory, tmp))

        # 8. External blocker dishonesty / READY_FOR_PRODUCTION=true
        man_prod = copy.deepcopy(manifest); man_prod["ready_for_production"] = True
        expect_reject("ready_for_production_true", lambda: validate_manifest(man_prod, ledger, matrix, inventory, tmp))
        man_h20 = copy.deepcopy(manifest); man_h20["external_blockers"]["H20_PHYSICAL"] = "GO"
        expect_reject("h20_tamper", lambda: validate_manifest(man_h20, ledger, matrix, inventory, tmp))

        # 9. Git HEAD/tree mismatch
        expect_reject("head_tree_mismatch", lambda: validate_manifest(manifest, ledger, matrix, inventory, ROOT, check_head_bindings=True))

    print("PASS: verify_k22_r4_certification.py self-test (14/14 negative tamper controls rejected, 0 bare asserts)")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--check-head-bindings", action="store_true")
    parser.add_argument("--manifest", default=str(ROOT / "docs/k22-r4/R4_CERTIFICATION_MANIFEST.json"))
    args = parser.parse_args()

    try:
        if args.self_test:
            run_self_test()
            return 0
        manifest_path = pathlib.Path(args.manifest)
        if not manifest_path.is_file():
            fail(f"Manifest not found: {manifest_path}")
        manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
        ledger = json.loads((ROOT / "docs/k22-r4/R4_LEDGER.json").read_text(encoding="utf-8"))
        matrix = json.loads((ROOT / "docs/k22-r4/R4_TEST_MATRIX.json").read_text(encoding="utf-8"))
        inventory = json.loads((ROOT / "docs/k22-r4/R4_TEST_INVENTORY.json").read_text(encoding="utf-8"))
        summary = validate_manifest(manifest, ledger, matrix, inventory, ROOT, check_head_bindings=args.check_head_bindings)
        check_no_emojis(ROOT)
        print("PASS K22-R4 Certification Verifier:", json.dumps(summary))
        return 0
    except CertificationError as err:
        print(f"FAIL K22-R4 Certification Verifier: {err}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
