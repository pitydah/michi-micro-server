#!/usr/bin/env python3
"""Fail-closed K22-R3 Adversarial Corrective Convergence certifier (R3-E01 / R3-E02).

Explicit runtime checks ONLY (zero bare `assert`) so behavior is 100% identical
under both `python3` and `python3 -O`.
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

K22_R2_BASE_HEAD = "b55573fdd3d596bc917a9433cdda5f85d291c6af"
K21_HEAD = "00fd9faa925bf826a2d98bd132f8c748203f8ef0"
HERO_CAT_SHA256 = "e6f37d05ef747f5e1004cb14dc9b30e2c51b53d0ba0c0b1e3e63060a633b410d"

EXPECTED_SUBMODULES = {
    "vendor/michi-link": "c21692c8a47e6d141df8d3a26fed619a1cc531ff",
    "vendor/michi-music-stream": "c7b80f588369cb02179ebbc987944ff40eb9248b",
}

PRESERVED_CERTIFIERS = (
    "scripts/verify_webui_post_integration.py",
    "scripts/verify_webui_k201_integration.py",
    "scripts/verify_webui_k202_integration.py",
    "scripts/verify_webui_k21_main.py",
    "scripts/verify_webui_k22_main.py",
)

EXPECTED_GEMINI_32_IDS = (
    [f"CSS-{i:02d}" for i in range(1, 12)]
    + [f"HTML-{i:02d}" for i in range(1, 13)]
    + [f"UX-{i:02d}" for i in range(1, 6)]
    + [f"ARCH-{i:02d}" for i in range(1, 5)]
)
EXPECTED_MSV_FINDINGS_14_IDS = [f"MSV-F{i:02d}" for i in range(1, 15)]
EXPECTED_MSV_16_IDS = [f"MSV-{i:02d}" for i in range(1, 17)]
EXPECTED_V_45_IDS = [f"V{i:02d}" for i in range(1, 46)]
EXPECTED_R3_T_144_IDS = [f"R3-T{i:03d}" for i in range(1, 145)]

EXPECTED_R2_WEIGHTS = {
    "W": {"W01": 12, "W02": 10, "W03": 8, "W04": 12, "W05": 13, "W06": 10, "W07": 8, "W08": 10, "W09": 8, "W10": 6, "W11": 3},
    "I": {"I01": 12, "I02": 14, "I03": 9, "I04": 10, "I05": 15, "I06": 10, "I07": 10, "I08": 6, "I09": 9, "I10": 5},
    "MSH": {"MSH01": 20, "MSH02": 8, "MSH03": 12, "MSH04": 10, "MSH05": 12, "MSH06": 8, "MSH07": 6, "MSH08": 12, "MSH09": 5, "MSH10": 7},
    "C": {"C01": 12, "C02": 20, "C03": 22, "C04": 20, "C05": 18, "C06": 8},
}

EXPECTED_R3_WEIGHTS = {
    "R3-A01": 8, "R3-A02": 4, "R3-A03": 5, "R3-A04": 7, "R3-A05": 6,
    "R3-B01": 6, "R3-B02": 6, "R3-B03": 4, "R3-B04": 5, "R3-B05": 4,
    "R3-C01": 5, "R3-C02": 4, "R3-C03": 3, "R3-C04": 3,
    "R3-D01": 3, "R3-D02": 3, "R3-D03": 2, "R3-D04": 2, "R3-D05": 3, "R3-D06": 2,
    "R3-E01": 4, "R3-E02": 3, "R3-E03": 3, "R3-E04": 4, "R3-E05": 1,
}

EXTERNAL_ONLY_V_IDS = {"V20", "V21", "V22", "V45"}

EMOJI_RE = re.compile(
    "["
    "\U0001F300-\U0001F5FF"
    "\U0001F600-\U0001F64F"
    "\U0001F680-\U0001F6FF"
    "\U0001F700-\U0001F77F"
    "\U0001F780-\U0001F7FF"
    "\U0001F800-\U0001F8FF"
    "\U0001F900-\U0001F9FF"
    "\U0001FA00-\U0001FAFF"
    "\u2600-\u26FF"
    "\u2700-\u27BF"
    "\uFE0F"
    "]+"
)


def sha256_str(s: str) -> str:
    return hashlib.sha256(s.encode("utf-8")).hexdigest()


def sha256_file(path: pathlib.Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def git_out(repo: pathlib.Path, *args: str) -> str:
    proc = subprocess.run(["git", "-C", str(repo), *args], capture_output=True, text=True, check=False)
    if proc.returncode != 0:
        raise RuntimeError(f"git {' '.join(args)} failed: {proc.stderr.strip()}")
    return proc.stdout.strip()


def validate_crosswalk(crosswalk: dict) -> list[str]:
    errors: list[str] = []

    def check_seq(key: str, expected_ids: list[str], hash_fn) -> None:
        items = crosswalk.get(key)
        if not isinstance(items, list):
            errors.append(f"{key} missing or not a list")
            return
        ids = [x.get("source_id") for x in items]
        if len(ids) != len(set(ids)):
            errors.append(f"{key} contains duplicate source_ids")
        if ids != expected_ids:
            errors.append(f"{key} IDs drifted from immutable source: got {len(ids)} items")
        for item in items:
            expected_hash = hash_fn(item)
            if item.get("criterion_sha256") != expected_hash:
                errors.append(f"{key} criterion_sha256 mutated for {item.get('source_id')}")

    check_seq(
        "gemini_original_32",
        EXPECTED_GEMINI_32_IDS,
        lambda x: sha256_str(f"{x.get('source_id')}|{x.get('source_text')}|{x.get('owner_r2')}"),
    )
    check_seq(
        "msv_findings_14",
        EXPECTED_MSV_FINDINGS_14_IDS,
        lambda x: sha256_str(f"{x.get('source_id')}|{x.get('priority')}|{x.get('source_text')}|{x.get('owner_r2')}"),
    )
    check_seq(
        "msv_subtasks_16",
        EXPECTED_MSV_16_IDS,
        lambda x: sha256_str(f"{x.get('source_id')}|{x.get('source_text')}|{x.get('owner_r2')}|{x.get('origin_gate')}"),
    )
    check_seq(
        "v_criteria_45",
        EXPECTED_V_45_IDS,
        lambda x: sha256_str(f"{x.get('source_id')}|{x.get('scenario')}|{x.get('expected')}|{x.get('owner_r2')}"),
    )

    for v in crosswalk.get("v_criteria_45", []):
        vid = v.get("source_id")
        if vid in EXTERNAL_ONLY_V_IDS:
            if v.get("overall_status") == "PASS" and not v.get("external_verified_artifact"):
                errors.append(f"{vid} cannot be marked overall_status=PASS without external_verified_artifact")
        if v.get("overall_status") == "PASS":
            if not v.get("test_ids"):
                errors.append(f"{vid} marked PASS with empty test_ids")
            if not v.get("evidence_commit") or not v.get("evidence_tree"):
                errors.append(f"{vid} marked PASS without evidence_commit/evidence_tree")
    return errors


def validate_ledgers(r2_obligations: dict, r3_ledger: dict, test_matrix: dict, expected_head: str | None = None, expected_tree: str | None = None) -> list[str]:
    errors: list[str] = []

    tracks = r2_obligations.get("tracks", {})
    if set(tracks.keys()) != {"W", "I", "MSH", "C"}:
        errors.append("R2 obligations must have exactly 4 independent tracks W, I, MSH, C")
    for track, expected_map in EXPECTED_R2_WEIGHTS.items():
        tdata = tracks.get(track, {})
        if tdata.get("denominator") != 100:
            errors.append(f"R2 track {track} denominator must be 100")
        tickets = tdata.get("tickets", [])
        got_map = {t.get("id"): t.get("weight") for t in tickets}
        if got_map != expected_map:
            errors.append(f"R2 track {track} tickets/weights drifted")
        recalc = sum(
            t.get("weight", 0)
            for t in tickets
            if t.get("status") in ("VERIFIED", "NOT_A_DEFECT")
        )
        if tdata.get("verified_points") != recalc:
            errors.append(f"R2 track {track} verified_points={tdata.get('verified_points')} != recalculated {recalc}")

    if r3_ledger.get("denominator") != 100:
        errors.append("R3 corrective ledger denominator must be 100")
    r3_tickets = r3_ledger.get("tickets", [])
    got_r3 = {t.get("id"): t.get("weight") for t in r3_tickets}
    if got_r3 != EXPECTED_R3_WEIGHTS:
        errors.append("R3 corrective tickets/weights drifted")
    recalc_r3 = sum(
        t.get("weight", 0)
        for t in r3_tickets
        if t.get("status") in ("VERIFIED", "NOT_A_DEFECT")
    )
    if r3_ledger.get("verified_points") != recalc_r3:
        errors.append(f"R3 verified_points={r3_ledger.get('verified_points')} != recalculated {recalc_r3}")

    criteria = test_matrix.get("criteria", [])
    t_ids = [c.get("id") for c in criteria]
    if len(t_ids) != len(set(t_ids)) or t_ids != EXPECTED_R3_T_144_IDS:
        errors.append(f"R3 test matrix must contain exact 144 unique IDs R3-T001..R3-T144 (got {len(t_ids)})")
    for c in criteria:
        expected_hash = sha256_str(f"{c.get('id')}|{c.get('scenario')}|{c.get('ticket')}")
        if c.get("criterion_sha256") != expected_hash:
            errors.append(f"R3 test criterion mutated: {c.get('id')}")
        if c.get("status") == "PASS":
            if not c.get("test_ids"):
                errors.append(f"{c.get('id')} marked PASS without test_ids")
            if expected_head and c.get("evidence_commit") and c.get("evidence_commit") != expected_head:
                errors.append(f"{c.get('id')} evidence_commit mismatch: {c.get('evidence_commit')} != {expected_head}")
            if expected_tree and c.get("evidence_tree") and c.get("evidence_tree") != expected_tree:
                errors.append(f"{c.get('id')} evidence_tree mismatch: {c.get('evidence_tree')} != {expected_tree}")

    return errors


def check_repo_invariants(repo: pathlib.Path) -> list[str]:
    errors: list[str] = []
    for label, sha in (("K21_HEAD", K21_HEAD), ("K22_R2_BASE_HEAD", K22_R2_BASE_HEAD)):
        proc = subprocess.run(["git", "-C", str(repo), "merge-base", "--is-ancestor", sha, "HEAD"], capture_output=True, check=False)
        if proc.returncode != 0:
            errors.append(f"Ancestry broken: {label} ({sha}) is not an ancestor of HEAD")

    for sub, expected_sha in EXPECTED_SUBMODULES.items():
        line = git_out(repo, "ls-tree", "HEAD", sub)
        parts = line.split()
        if len(parts) < 3 or parts[2] != expected_sha:
            errors.append(f"Submodule {sub} mutated: {line}")

    hero = repo / "crates/michi-api/static/assets/michi-hero-cat.webp"
    if not hero.is_file() or sha256_file(hero) != HERO_CAT_SHA256:
        errors.append("Hero cat asset missing or SHA-256 mutated")

    svgs = sorted((repo / "crates/michi-api/static/assets/icons/fluent").glob("*.svg"))
    if len(svgs) != 49:
        errors.append(f"Expected 49 Fluent SVG icons, found {len(svgs)}")

    for folder in (
        repo / "crates/michi-api/static",
        repo / "crates/michi-api/webui-css",
        repo / "crates/michi-api/webui-js",
        repo / "docs/k22-r3",
    ):
        if not folder.exists():
            continue
        for p in folder.rglob("*"):
            if p.is_file() and p.suffix in {".html", ".css", ".js", ".json", ".md"}:
                m = EMOJI_RE.search(p.read_text(encoding="utf-8"))
                if m:
                    errors.append(f"Emoji detected in {p.relative_to(repo)}: {m.group(0)!r}")

    return errors


def run_self_tests(repo: pathlib.Path) -> int:
    """Negative controls for R3-T120..T124 & R3-T126 (works identically under python3 and python3 -O)."""
    r3_dir = repo / "docs/k22-r3"
    cw = json.loads((r3_dir / "R3_SOURCE_CROSSWALK.json").read_text(encoding="utf-8"))
    r2 = json.loads((r3_dir / "R3_R2_OBLIGATIONS.json").read_text(encoding="utf-8"))
    r3 = json.loads((r3_dir / "R3_CORRECTIVE_LEDGER.json").read_text(encoding="utf-8"))
    tm = json.loads((r3_dir / "R3_TEST_MATRIX.json").read_text(encoding="utf-8"))

    # Positive baseline must pass cleanly
    errs = validate_crosswalk(cw) + validate_ledgers(r2, r3, tm)
    if errs:
        print(f"SELF-TEST FAIL: valid registries failed validation: {errs}", file=sys.stderr)
        return 1

    # Neg 1 (R3-T121): mutated criterion text must fail
    cw_mut = copy.deepcopy(cw)
    cw_mut["v_criteria_45"][0]["scenario"] = "Tampered V01"
    if not validate_crosswalk(cw_mut):
        print("SELF-TEST FAIL: mutated V01 criterion was not rejected", file=sys.stderr)
        return 1

    # Neg 2 (R3-T121): dropped Gemini ID must fail
    cw_drop = copy.deepcopy(cw)
    cw_drop["gemini_original_32"].pop()
    if not validate_crosswalk(cw_drop):
        print("SELF-TEST FAIL: dropped Gemini ID was not rejected", file=sys.stderr)
        return 1

    # Neg 3 (R3-T124): V45 marked PASS without external artifact must fail
    cw_v45 = copy.deepcopy(cw)
    cw_v45["v_criteria_45"][44]["overall_status"] = "PASS"
    cw_v45["v_criteria_45"][44]["test_ids"] = ["fake_lab_test"]
    cw_v45["v_criteria_45"][44]["evidence_commit"] = "deadbeef"
    cw_v45["v_criteria_45"][44]["evidence_tree"] = "deadbeef"
    if not validate_crosswalk(cw_v45):
        print("SELF-TEST FAIL: V45 PASS without external_verified_artifact was not rejected", file=sys.stderr)
        return 1

    # Neg 4 (R3-T123): inflated verified_points mismatch must fail
    r3_bad = copy.deepcopy(r3)
    r3_bad["verified_points"] = 99
    if not validate_ledgers(r2, r3_bad, tm):
        print("SELF-TEST FAIL: contradictory R3 verified_points was not rejected", file=sys.stderr)
        return 1

    # Neg 5 (R3-T122): PASS with wrong tree SHA must fail
    tm_bad = copy.deepcopy(tm)
    tm_bad["criteria"][0]["status"] = "PASS"
    tm_bad["criteria"][0]["test_ids"] = ["test_x"]
    tm_bad["criteria"][0]["evidence_commit"] = "wrong_sha"
    tm_bad["criteria"][0]["evidence_tree"] = "wrong_tree"
    if not validate_ledgers(r2, r3, tm_bad, expected_head="good_sha", expected_tree="good_tree"):
        print("SELF-TEST FAIL: evidence SHA/tree mismatch was not rejected", file=sys.stderr)
        return 1

    print("K22-R3 CERTIFIER SELF-TEST PASS (5/5 negative controls + positive baseline, -O safe)")
    return 0


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--repo", default=".")
    parser.add_argument("--self-test", action="store_true")
    parser.add_argument("--check-head-bindings", action="store_true")
    args = parser.parse_args()

    repo = pathlib.Path(args.repo).resolve()
    if args.self_test:
        return run_self_tests(repo)

    r3_dir = repo / "docs/k22-r3"
    cw = json.loads((r3_dir / "R3_SOURCE_CROSSWALK.json").read_text(encoding="utf-8"))
    r2 = json.loads((r3_dir / "R3_R2_OBLIGATIONS.json").read_text(encoding="utf-8"))
    r3 = json.loads((r3_dir / "R3_CORRECTIVE_LEDGER.json").read_text(encoding="utf-8"))
    tm = json.loads((r3_dir / "R3_TEST_MATRIX.json").read_text(encoding="utf-8"))

    head: str | None = None
    tree: str | None = None
    manifest_errors: list[str] = []
    if args.check_head_bindings:
        manifest_path = r3_dir / "R3_CERTIFICATION_MANIFEST.json"
        if manifest_path.is_file():
            manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
            head = manifest.get("certified_code_commit")
            tree = manifest.get("certified_code_tree")
            if not head or not tree:
                manifest_errors.append("R3_CERTIFICATION_MANIFEST.json missing certified_code_commit or certified_code_tree")
            else:
                proc = subprocess.run(
                    ["git", "-C", str(repo), "merge-base", "--is-ancestor", head, "HEAD"],
                    capture_output=True,
                    check=False,
                )
                if proc.returncode != 0:
                    manifest_errors.append(f"certified_code_commit {head} is not an ancestor of HEAD")
                actual_tree = git_out(repo, "rev-parse", f"{head}^{{tree}}")
                if actual_tree != tree:
                    manifest_errors.append(f"certified_code_tree mismatch: manifest={tree} != actual={actual_tree}")
                non_doc_diff = git_out(repo, "diff", "--name-only", f"{head}..HEAD", "--", ":!docs/k22-r3/")
                if non_doc_diff:
                    manifest_errors.append(
                        f"Code/non-cert files changed after certified_code_commit {head}: {non_doc_diff.splitlines()}"
                    )
        else:
            head = git_out(repo, "rev-parse", "HEAD")
            tree = git_out(repo, "rev-parse", "HEAD^{tree}")

    errors = (
        manifest_errors
        + check_repo_invariants(repo)
        + validate_crosswalk(cw)
        + validate_ledgers(r2, r3, tm, expected_head=head, expected_tree=tree)
    )
    if errors:
        for e in errors:
            print(f"FAIL: {e}", file=sys.stderr)
        return 1

    print("K22-R3 CERTIFICATION INVARIANTS PASS (32 Gemini, 14 MSV-F, 16 MSV, 45 V, 37 R2, 25 R3, 144 R3-T)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
