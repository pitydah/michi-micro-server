#!/usr/bin/env python3
"""Versioned WUI-K22-R2 (W + I + MSH + C) provenance, asset canon, zero-emoji,
historical certifier immutability, R07 artifact & R09 zero-silent-skip JUnit certifier.

Preserves historical certifiers untouched (verified byte-for-byte against K21_HEAD):
  - scripts/verify_webui_post_integration.py (K19 / K20)
  - scripts/verify_webui_k201_integration.py (K20.1)
  - scripts/verify_webui_k202_integration.py (K20.2)
  - scripts/verify_webui_k21_main.py (K21)

Explicit runtime checks ONLY (zero bare `assert`) so behavior is 100% identical
under `python3` and `python3 -O`.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import pathlib
import re
import subprocess
import sys
import tempfile
import xml.etree.ElementTree as ET

MAIN_PREMERGE_HEAD = "05f1835d93ebeb7bda481c3ea10604eb9c350f5f"
K19_HEAD = "5f854b06f9e1dda82e9dd18db977f70859edc1c9"
K20_HEAD = "47eec818473aea0eea80449af7c12be987b5a848"
K201_HEAD = "9e9ca6a15579634e9a01871d080a6f9d7e6d3fd6"
K202_A_HEAD = "09157241c127722ac0603e6a655b08e5fdde2f1d"
K202_HEAD = "3ae87ea40e0be2e153d6481e75c66679b0da9367"
MAIN_K202_MERGED_HEAD = "cb5919fd4d92d3fc76cd1708ef105d02c050fbd3"
K21_HEAD = "00fd9faa925bf826a2d98bd132f8c748203f8ef0"

REQUIRED_ANCESTORS = (
    ("MAIN_PREMERGE_HEAD", MAIN_PREMERGE_HEAD),
    ("K19_HEAD", K19_HEAD),
    ("K20_HEAD", K20_HEAD),
    ("K201_HEAD", K201_HEAD),
    ("K202_A_HEAD", K202_A_HEAD),
    ("K202_HEAD", K202_HEAD),
    ("MAIN_K202_MERGED_HEAD", MAIN_K202_MERGED_HEAD),
    ("K21_HEAD", K21_HEAD),
)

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
)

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


def sha256_file(path: pathlib.Path) -> str:
    return hashlib.sha256(path.read_bytes()).hexdigest()


def git_out(repo: pathlib.Path, *args: str) -> str:
    proc = subprocess.run(
        ["git", "-C", str(repo), *args],
        capture_output=True,
        text=True,
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"git {' '.join(args)} failed: {proc.stderr.strip()}")
    return proc.stdout.strip()


def git_show_bytes(repo: pathlib.Path, rev_path: str) -> bytes:
    proc = subprocess.run(
        ["git", "-C", str(repo), "show", rev_path],
        capture_output=True,
        check=False,
    )
    if proc.returncode != 0:
        raise RuntimeError(f"git show {rev_path} failed: {proc.stderr.decode('utf-8', 'replace').strip()}")
    return proc.stdout


def check_ancestry(repo: pathlib.Path) -> dict:
    verified = {}
    for label, sha in REQUIRED_ANCESTORS:
        proc = subprocess.run(
            ["git", "-C", str(repo), "merge-base", "--is-ancestor", sha, "HEAD"],
            capture_output=True,
            check=False,
        )
        if proc.returncode != 0:
            raise RuntimeError(f"Ancestry broken: {label} ({sha}) is not an ancestor of HEAD")
        verified[label] = sha
    return verified


def check_submodules(repo: pathlib.Path) -> dict:
    actual = {}
    for sub_path, expected_sha in EXPECTED_SUBMODULES.items():
        tree_line = git_out(repo, "ls-tree", "HEAD", sub_path)
        parts = tree_line.split()
        if len(parts) < 3 or parts[1] != "commit":
            raise RuntimeError(f"Submodule {sub_path} missing or not a gitlink commit: {tree_line!r}")
        if parts[2] != expected_sha:
            raise RuntimeError(f"Submodule {sub_path} mutated: got {parts[2]}, expected {expected_sha}")
        actual[sub_path] = parts[2]
    return actual


def check_assets_and_preserved_certifiers(repo: pathlib.Path) -> dict:
    hero_path = repo / "crates/michi-api/static/assets/michi-hero-cat.webp"
    if not hero_path.is_file():
        raise RuntimeError(f"Missing hero asset: {hero_path}")
    hero_sha = sha256_file(hero_path)
    if hero_sha != HERO_CAT_SHA256:
        raise RuntimeError(f"michi-hero-cat.webp hash mismatch: {hero_sha} != {HERO_CAT_SHA256}")

    fluent_dir = repo / "crates/michi-api/static/assets/icons/fluent"
    svgs = sorted(fluent_dir.glob("*.svg"))
    if len(svgs) != 49:
        raise RuntimeError(f"Expected 49 Fluent SVG icons, found {len(svgs)}")
    for svg in svgs:
        rel = svg.relative_to(repo).as_posix()
        base_bytes = git_show_bytes(repo, f"{K21_HEAD}:{rel}")
        if svg.read_bytes() != base_bytes:
            raise RuntimeError(f"Fluent SVG icon mutated relative to K21_HEAD: {rel}")

    certifier_hashes = {}
    for rel in PRESERVED_CERTIFIERS:
        p = repo / rel
        if not p.is_file():
            raise RuntimeError(f"Preserved certifier missing: {rel}")
        base_bytes = git_show_bytes(repo, f"{K21_HEAD}:{rel}")
        cur_bytes = p.read_bytes()
        if cur_bytes != base_bytes:
            raise RuntimeError(f"Preserved historical certifier modified: {rel}")
        certifier_hashes[rel] = hashlib.sha256(cur_bytes).hexdigest()

    return {
        "hero_cat_sha256": hero_sha,
        "fluent_svg_count": len(svgs),
        "preserved_certifiers": certifier_hashes,
    }


def scan_text_for_emojis(text: str, label: str) -> None:
    m = EMOJI_RE.search(text)
    if m:
        raise RuntimeError(f"Emoji detected in {label}: {m.group(0)!r}")


def check_zero_emojis(repo: pathlib.Path) -> int:
    targets = []
    static_root = repo / "crates/michi-api/static"
    for p in static_root.rglob("*"):
        if p.is_file() and p.suffix in {".html", ".css", ".js", ".json"}:
            targets.append(p)
    for folder in (
        repo / "crates/michi-api/webui-css",
        repo / "crates/michi-api/webui-js",
        repo / "docs/webui-k22",
        repo / "docs/interop/k22",
    ):
        if folder.exists():
            for p in folder.rglob("*"):
                if p.is_file() and p.suffix in {".css", ".js", ".md", ".json"}:
                    targets.append(p)

    for path in sorted(set(targets)):
        scan_text_for_emojis(path.read_text(encoding="utf-8"), str(path.relative_to(repo)))
    return len(set(targets))


def verify_k19_summary(summary_path: pathlib.Path) -> dict:
    if not summary_path.is_file():
        raise RuntimeError(f"K19 summary.json not found: {summary_path}")
    data = json.loads(summary_path.read_text(encoding="utf-8"))
    results = data.get("results") or data.get("checks")
    if not isinstance(results, list) or len(results) != 48:
        raise RuntimeError(f"Expected 48 K19 checks in summary.json, got {len(results) if isinstance(results, list) else type(results)}")
    names = [r.get("gate") or r.get("name") or r.get("script") for r in results]
    if len(set(names)) != 48:
        raise RuntimeError(f"Duplicate or missing check names in K19 summary.json: {len(set(names))} unique")
    failed = [r for r in results if not (r.get("ok") is True or r.get("status") == "PASS" or r.get("exit_code") == 0)]
    if failed:
        raise RuntimeError(f"K19 summary contains failing checks: {failed}")
    return {"checks_passed": 48, "summary_sha256": sha256_file(summary_path)}


def verify_junit_xml(path: pathlib.Path) -> dict:
    if not path.is_file() or path.is_symlink() or path.stat().st_size == 0:
        raise RuntimeError(f"Invalid or missing JUnit XML: {path}")
    root = ET.parse(path).getroot()
    suites = [root] if root.tag == "testsuite" else list(root.findall(".//testsuite"))
    if not suites:
        raise RuntimeError(f"No <testsuite> elements in JUnit XML: {path}")
    total_tests = 0
    for s in suites:
        tests = int(s.attrib.get("tests", "0"))
        failures = int(s.attrib.get("failures", "0"))
        errors = int(s.attrib.get("errors", "0"))
        skipped = int(s.attrib.get("skipped", "0"))
        total_tests += tests
        if failures != 0 or errors != 0 or skipped != 0:
            raise RuntimeError(
                f"R09 JUnit violation in {path}: tests={tests} failures={failures} errors={errors} skipped={skipped}"
            )
    if total_tests <= 0:
        raise RuntimeError(f"R09 zero-test violation in {path}: total_tests={total_tests}")
    return {"file": str(path), "tests": total_tests, "failures": 0, "errors": 0, "skipped": 0}


def verify_individual_files(paths: list[pathlib.Path]) -> list[dict]:
    records = []
    for p in paths:
        if not p.exists() or p.is_symlink() or not p.is_file():
            raise RuntimeError(f"R07 artifact missing or symlink: {p}")
        size = p.stat().st_size
        if size <= 0:
            raise RuntimeError(f"R07 artifact is empty: {p}")
        if p.suffix == ".json":
            json.loads(p.read_text(encoding="utf-8"))
        elif p.suffix == ".xml":
            ET.parse(p)
        records.append({"path": str(p), "bytes": size, "sha256": sha256_file(p)})
    return records


def run_self_test() -> int:
    # Negative control 1: emoji detection must fail
    emoji_caught = False
    try:
        scan_text_for_emojis("Status \u2705 OK", "self-test-emoji")
    except RuntimeError:
        emoji_caught = True
    if not emoji_caught:
        raise RuntimeError("Self-test FAILED: emoji detector did not reject emoji")

    # Negative control 2: R09 skipped JUnit test must fail
    with tempfile.TemporaryDirectory() as tmp:
        td = pathlib.Path(tmp)
        bad_xml = td / "skipped.xml"
        bad_xml.write_text('<testsuite tests="3" failures="0" errors="0" skipped="1"></testsuite>', encoding="utf-8")
        skip_caught = False
        try:
            verify_junit_xml(bad_xml)
        except RuntimeError:
            skip_caught = True
        if not skip_caught:
            raise RuntimeError("Self-test FAILED: R09 JUnit verifier did not reject skipped=1")

        good_xml = td / "good.xml"
        good_xml.write_text('<testsuite tests="2" failures="0" errors="0" skipped="0"></testsuite>', encoding="utf-8")
        res = verify_junit_xml(good_xml)
        if res["tests"] != 2:
            raise RuntimeError(f"Self-test FAILED: unexpected good XML count {res}")

        # Negative control 3: R07 empty file must fail
        empty_f = td / "empty.json"
        empty_f.write_text("", encoding="utf-8")
        empty_caught = False
        try:
            verify_individual_files([empty_f])
        except RuntimeError:
            empty_caught = True
        if not empty_caught:
            raise RuntimeError("Self-test FAILED: R07 verifier did not reject empty file")

    print("PASS verify_webui_k22_main.py self-test (python3 and python3 -O safe, 0 bare asserts)")
    return 0


def main(argv: list[str] | None = None) -> int:
    ap = argparse.ArgumentParser(description="WUI-K22-R2 Main Certifier")
    ap.add_argument("--repo", type=pathlib.Path, default=None)
    ap.add_argument("--summary", type=pathlib.Path, default=None)
    ap.add_argument("--write-binding", type=pathlib.Path, default=None)
    ap.add_argument("--binding", type=pathlib.Path, default=None)
    ap.add_argument("--expected-head", default=None)
    ap.add_argument("--expected-tree", default=None)
    ap.add_argument("--verify-junit", nargs="*", type=pathlib.Path, default=[])
    ap.add_argument("--verify-files", nargs="*", type=pathlib.Path, default=[])
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args(argv)

    if args.self_test:
        return run_self_test()

    report: dict = {"schema": "michi.webui.k22.certification.v1"}

    if args.repo is not None:
        repo = args.repo.resolve()
        head = git_out(repo, "rev-parse", "HEAD")
        tree = git_out(repo, "rev-parse", "HEAD^{tree}")
        if args.expected_head and head != args.expected_head:
            raise RuntimeError(f"HEAD mismatch: {head} != {args.expected_head}")
        if args.expected_tree and tree != args.expected_tree:
            raise RuntimeError(f"Tree mismatch: {tree} != {args.expected_tree}")
        report["head"] = head
        report["tree"] = tree
        report["ancestry"] = check_ancestry(repo)
        report["submodules"] = check_submodules(repo)
        report["assets"] = check_assets_and_preserved_certifiers(repo)
        report["zero_emoji_files_audited"] = check_zero_emojis(repo)

        if args.summary:
            k19 = verify_k19_summary(args.summary)
            report["k19_summary"] = k19
            if args.write_binding:
                binding = {
                    "schema": "michi.webui.k22.execution_binding.v1",
                    "head": head,
                    "tree": tree,
                    "summary_sha256": k19["summary_sha256"],
                }
                args.write_binding.parent.mkdir(parents=True, exist_ok=True)
                args.write_binding.write_text(json.dumps(binding, indent=2) + "\n", encoding="utf-8")
            if args.binding:
                b = json.loads(args.binding.read_text(encoding="utf-8"))
                if b.get("head") != head or b.get("tree") != tree or b.get("summary_sha256") != k19["summary_sha256"]:
                    raise RuntimeError(f"Execution binding mismatch: {b}")
                report["binding_verified"] = True

    if args.verify_junit:
        report["junit_verified"] = [verify_junit_xml(p) for p in args.verify_junit]

    if args.verify_files:
        report["files_verified"] = verify_individual_files(args.verify_files)

    report["status"] = "PASS"
    print(json.dumps(report, indent=2))
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
