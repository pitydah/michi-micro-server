#!/usr/bin/env python3
"""Versioned WUI-K21 Development Bunker (development_main) provenance, asset canon,
R07 individual artifact & R09 zero-silent-skip JUnit certifier.

Preserves historical certifiers untouched:
  - scripts/verify_webui_post_integration.py (K19 / K20)
  - scripts/verify_webui_k201_integration.py (K20.1)
  - scripts/verify_webui_k202_integration.py (K20.2)
  - tests/e2e/test_r173_pairing_browser_e2e.py (R1.7.3)

Enforces on canonical main (baseline MAIN_K202_MERGED_HEAD = cb5919fd4d92d3fc76cd1708ef105d02c050fbd3):
  - Full historical ancestry chain: pre-merge main -> K19 -> K20 -> K20.1 -> K20.2 -> MAIN_K202_MERGED_HEAD
  - Strict explicit file-level allowlist relative to MAIN_K202_MERGED_HEAD (NO wildcard `crates/`)
  - Submodule gitlink immutability (vendor/michi-link, vendor/michi-music-stream)
  - Byte-for-byte preservation of michi-hero-cat.webp and all 49 canonical Fluent SVGs
  - Recursive zero-emoji + CSS hex-escape audit across served UI assets and K21 docs
  - 48/48 unique K19 summary.json verification + execution binding
  - R07 individual required artifact verification (existence, non-symlink, >0 bytes, valid JSON, SHA-256)
  - R09 zero-silent-skip JUnit XML verification (tests > 0, failures == 0, errors == 0, skipped == 0)
  - Explicit runtime checks (never bare `assert`) so behavior is identical under `python3` and `python3 -O`.
"""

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
MAIN_K202_MERGED_TREE = "858f4b27403829eea5a5f385193590c62f8a6399"

REQUIRED_ANCESTORS = (
    ("MAIN_PREMERGE_HEAD", MAIN_PREMERGE_HEAD),
    ("K19_HEAD", K19_HEAD),
    ("K20_HEAD", K20_HEAD),
    ("K201_HEAD", K201_HEAD),
    ("K202_A_HEAD", K202_A_HEAD),
    ("K202_HEAD", K202_HEAD),
    ("MAIN_K202_MERGED_HEAD", MAIN_K202_MERGED_HEAD),
)

HERO_CAT_SHA256 = "e6f37d05ef747f5e1004cb14dc9b30e2c51b53d0ba0c0b1e3e63060a633b410d"

EXPECTED_SUBMODULES = {
    "vendor/michi-link": "c21692c8a47e6d141df8d3a26fed619a1cc531ff",
    "vendor/michi-music-stream": "c7b80f588369cb02179ebbc987944ff40eb9248b",
}

# Explicit file-level allowlist for K21 development_main (NO wildcard crates/)
AUTHORIZED_K21_PATHS = frozenset({
    # M04 (PR #11 transcoding capability truth) & Phase B (sanitized pairing observability + tests)
    "crates/michi-api/src/server_caps.rs",
    "crates/michi-api/src/routes/v1/pair.rs",
    "crates/michi-api/src/routes/v1/aircat.rs",
    "crates/michi-api/tests/api.rs",
    "crates/michi-api/tests/interop_r1_7_3_2_convergence_tests.rs",
    # M03 / Phase A WebUI modular assets and compiled bundles
    "crates/michi-api/static/index.html",
    "crates/michi-api/static/styles.css",
    "crates/michi-api/static/app.js",
    "crates/michi-api/static/hero-cat.css",
    "crates/michi-api/webui-css/01-foundation.css",
    "crates/michi-api/webui-css/02-settings-devices.css",
    "crates/michi-api/webui-css/03-responsive-compat.css",
    "crates/michi-api/webui-css/04-fluent-icons.css",
    "crates/michi-api/webui-css/05-system-settings.css",
    "crates/michi-api/webui-css/06-quiet-hifi-shell.css",
    "crates/michi-api/webui-css/07-music-settings-index.css",
    "crates/michi-api/webui-css/08-device-service-panels.css",
    "crates/michi-api/webui-css/09-accessibility.css",
    "crates/michi-api/webui-js/02-session-locale.js",
    "crates/michi-api/webui-js/03-state-ui.js",
    "crates/michi-api/webui-js/04-shell-lifecycle.js",
    "crates/michi-api/webui-js/05-live-status.js",
    "crates/michi-api/webui-js/06-library.js",
    "crates/michi-api/webui-js/07-playback.js",
    "crates/michi-api/webui-js/08-link.js",
    "crates/michi-api/webui-js/09-playlists-history.js",
    "crates/michi-api/webui-js/10-rooms-sources.js",
    "crates/michi-api/webui-js/11-sync-handoff.js",
    "crates/michi-api/webui-js/12-settings.js",
    "crates/michi-api/webui-js/13-services.js",
    "crates/michi-api/webui-js/14-chains.js",
    "crates/michi-api/webui-js/15-startup-actions.js",
    # M05 / Phase A / Phase B / Phase C certification, visual, and E2E gates
    ".github/workflows/ci.yml",
    "scripts/verify_webui_k21_main.py",
    "scripts/test_webui_k21_visual.py",
    "scripts/test_webui_k202_visual.py",
    "tests/e2e/test_r1731_webui_visual_branding_protection.py",
    "tests/e2e/test_webui_k21_gates.py",
    "tests/e2e/test_webui_k202_gates.py",
    "tests/e2e/test_ms_ph10_pairing_recovery.py",
})

AUTHORIZED_K21_REGEXES = (
    re.compile(r"^crates/michi-api/static/i18n/(de|en|es|fr|it|ja|pt|ru|zh)\.json$"),
    re.compile(r"^docs/webui-k21/[A-Za-z0-9._/-]+$"),
    re.compile(r"^docs/interop/k21/[A-Za-z0-9._/-]+$"),
)

FORBIDDEN_PINNED_FILES = frozenset({
    "scripts/verify_webui_post_integration.py",
    "scripts/verify_webui_k201_integration.py",
    "scripts/verify_webui_k202_integration.py",
    "tests/e2e/test_r173_pairing_browser_e2e.py",
    "crates/michi-api/static/assets/michi-hero-cat.webp",
    "Cargo.toml",
    "Cargo.lock",
    "vendor/michi-link",
    "vendor/michi-music-stream",
})

EMOJI_RE = re.compile(
    "["
    "\U0001F300-\U0001FAFF"
    "\U00002600-\U000027BF"
    "\U0001F1E6-\U0001F1FF"
    "\uFE0F"
    "\u200D"
    "]"
)
CSS_EMOJI_ESCAPE_RE = re.compile(
    r"\\(?:1[fF][3-9a-fA-F][0-9a-fA-F]{2}|2[67][0-9a-fA-F]{2}|[fF][eE]0[fF]|200[dD])(?:\s|$|['\"])"
)


class CertError(RuntimeError):
    pass


def require(cond: bool, msg: str):
    if not cond:
        raise CertError(msg)


def sha256_file(path: pathlib.Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(65536), b""):
            h.update(chunk)
    return h.hexdigest()


def git(repo: pathlib.Path, *args: str) -> str:
    proc = subprocess.run(["git", "-C", str(repo), *args], text=True, capture_output=True)
    if proc.returncode != 0:
        raise CertError(f"git {' '.join(args)} failed: {proc.stderr.strip()}")
    return proc.stdout.strip()


def is_ancestor(repo: pathlib.Path, anc: str, desc: str) -> bool:
    proc = subprocess.run(
        ["git", "-C", str(repo), "merge-base", "--is-ancestor", anc, desc],
        capture_output=True,
    )
    return proc.returncode == 0


def is_k21_authorized_path(rel: str) -> bool:
    if rel in FORBIDDEN_PINNED_FILES:
        return False
    if rel in AUTHORIZED_K21_PATHS:
        return True
    return any(rx.match(rel) for rx in AUTHORIZED_K21_REGEXES)


def find_emoji_violations(text: str, check_css_escapes: bool = False):
    hits = list(EMOJI_RE.findall(text))
    if check_css_escapes:
        hits.extend(CSS_EMOJI_ESCAPE_RE.findall(text))
    return hits


def validate_summary_data(summary: dict, logs_dir: pathlib.Path) -> dict:
    require(isinstance(summary, dict), "summary.json root must be an object")
    results = summary.get("results")
    require(isinstance(results, list), "summary.json missing results list")
    require(len(results) == 48, f"Expected exactly 48 K19 gates in summary.json, got {len(results)}")
    seen = set()
    for row in results:
        require(isinstance(row, dict), "summary.json row must be an object")
        name = row.get("gate")
        require(isinstance(name, str) and bool(name.strip()), "summary.json row missing gate name")
        require(name not in seen, f"Duplicate gate in summary.json: {name}")
        seen.add(name)
        require(row.get("status") == "PASS", f"Gate status not PASS in summary.json: {name} ({row.get('status')})")
        require(row.get("exit_code") == 0, f"Gate failed in summary.json: {name} (exit_code={row.get('exit_code')})")
        log_name = row.get("log")
        if log_name:
            lp = pathlib.Path(log_name)
            if not lp.is_absolute():
                lp = logs_dir / lp
            require(lp.is_file() and not lp.is_symlink(), f"Missing log for gate {name}: {lp}")
            expected_sha = row.get("log_sha256")
            if expected_sha:
                require(sha256_file(lp) == expected_sha, f"Tampered log SHA-256 for gate {name}: {lp}")
    return {"gates_verified": len(seen), "all_passed": True}


def verify_r09_junit_files(junit_paths: list[pathlib.Path]) -> dict:
    """R09 zero-silent-skip verifier: every mandatory JUnit XML must have tests > 0 and 0 skips/failures/errors."""
    summary = {}
    for p in junit_paths:
        require(not p.is_symlink(), f"R09 JUnit path cannot be a symlink: {p}")
        require(p.is_file(), f"R09 JUnit XML missing: {p}")
        require(p.stat().st_size > 0, f"R09 JUnit XML is empty: {p}")
        try:
            root = ET.parse(p).getroot()
        except Exception as exc:
            raise CertError(f"R09 malformed JUnit XML {p}: {exc}") from exc

        suites = [root] if root.tag == "testsuite" else list(root.findall("testsuite"))
        require(len(suites) > 0, f"R09 JUnit XML has no <testsuite> elements: {p}")

        total_tests = 0
        total_failures = 0
        total_errors = 0
        total_skipped = 0
        skipped_names = []
        failed_names = []

        for suite in suites:
            for tc in suite.findall("testcase"):
                total_tests += 1
                tc_name = f"{tc.attrib.get('classname', '')}::{tc.attrib.get('name', '')}"
                if tc.find("skipped") is not None:
                    total_skipped += 1
                    skipped_names.append(tc_name)
                if tc.find("failure") is not None:
                    total_failures += 1
                    failed_names.append(tc_name)
                if tc.find("error") is not None:
                    total_errors += 1
                    failed_names.append(tc_name)
            # Also honor suite-level counters if higher than testcase elements
            suite_skips = int(suite.attrib.get("skipped", "0") or "0")
            if suite_skips > total_skipped:
                total_skipped = suite_skips

        require(total_tests > 0, f"R09 JUnit XML {p} executed 0 tests")
        require(
            total_skipped == 0,
            f"R09 SILENT SKIP VIOLATION in {p}: skipped={total_skipped}, cases={skipped_names}",
        )
        require(
            total_failures == 0 and total_errors == 0,
            f"R09 TEST FAILURE in {p}: failures={total_failures}, errors={total_errors}, cases={failed_names}",
        )
        summary[p.name] = {
            "tests": total_tests,
            "failures": total_failures,
            "errors": total_errors,
            "skipped": total_skipped,
            "sha256": sha256_file(p),
        }
    return summary


def verify_r07_files(files_spec: list[pathlib.Path]) -> dict:
    """R07 pre-upload verifier: every required artifact must exist, be non-empty, and parse cleanly if JSON."""
    records = {}
    for p in files_spec:
        require(not p.is_symlink(), f"R07 artifact cannot be a symlink: {p}")
        require(p.is_file(), f"R07 required artifact missing: {p}")
        size = p.stat().st_size
        require(size > 0, f"R07 required artifact is empty (0 bytes): {p}")
        if p.suffix.lower() == ".json":
            try:
                parsed = json.loads(p.read_text(encoding="utf-8"))
            except Exception as exc:
                raise CertError(f"R07 malformed JSON artifact {p}: {exc}") from exc
            require(isinstance(parsed, (dict, list)) and len(parsed) > 0, f"R07 empty JSON structure: {p}")
        records[p.name] = {"size_bytes": size, "sha256": sha256_file(p)}
    return records


def write_binding(repo: pathlib.Path, summary_path: pathlib.Path, out_path: pathlib.Path) -> dict:
    require(not summary_path.is_symlink(), "Summary path cannot be a symlink")
    require(summary_path.is_file(), f"Missing summary: {summary_path}")
    head = git(repo, "rev-parse", "HEAD")
    tree = git(repo, "rev-parse", "HEAD^{tree}")
    status = git(repo, "status", "--porcelain=v1")
    require(status == "", f"Cannot bind dirty working tree:\n{status}")
    binding = {
        "schema": "michi.webui.k21.execution_binding.v1",
        "mode": "development_main",
        "head_commit": head,
        "head_tree": tree,
        "base_commit": MAIN_K202_MERGED_HEAD,
        "summary_sha256": sha256_file(summary_path),
    }
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(binding, indent=2) + "\n", encoding="utf-8")
    return binding


def verify_repo(
    repo: pathlib.Path,
    summary_path: pathlib.Path,
    binding_path: pathlib.Path,
    expected_head: str | None = None,
    expected_tree: str | None = None,
    verify_files: list[pathlib.Path] | None = None,
    verify_junit: list[pathlib.Path] | None = None,
) -> dict:
    head = git(repo, "rev-parse", "HEAD")
    tree = git(repo, "rev-parse", "HEAD^{tree}")
    status = git(repo, "status", "--porcelain=v1")
    require(status == "", f"Working tree must be clean for certification:\n{status}")

    if expected_head:
        require(head == expected_head, f"HEAD mismatch: {head} != {expected_head}")
    if expected_tree:
        require(tree == expected_tree, f"Tree mismatch: {tree} != {expected_tree}")

    ancestors_verified = {}
    for label, anc_sha in REQUIRED_ANCESTORS:
        require(is_ancestor(repo, anc_sha, head), f"HEAD does not descend from {label} ({anc_sha})")
        ancestors_verified[label] = anc_sha

    merged_tree = git(repo, "rev-parse", f"{MAIN_K202_MERGED_HEAD}^{{tree}}")
    require(
        merged_tree == MAIN_K202_MERGED_TREE,
        f"MAIN_K202_MERGED_HEAD tree mismatch: {merged_tree} != {MAIN_K202_MERGED_TREE}",
    )

    # Check MAIN_K202_MERGED_HEAD..HEAD changed files against strict K21 allowlist
    changed_raw = git(repo, "diff", "--name-only", f"{MAIN_K202_MERGED_HEAD}..HEAD")
    changed_files = [line.strip() for line in changed_raw.splitlines() if line.strip()]
    disallowed = [p for p in changed_files if not is_k21_authorized_path(p)]
    require(not disallowed, f"Disallowed paths modified relative to MAIN_K202_MERGED_HEAD: {disallowed}")

    # Verify submodule gitlinks untouched
    for sub_path, expected_sha in EXPECTED_SUBMODULES.items():
        ls_out = git(repo, "ls-tree", "HEAD", sub_path)
        parts = ls_out.split()
        require(len(parts) >= 3 and parts[1] == "commit", f"Invalid submodule entry for {sub_path}: {ls_out}")
        require(parts[2] == expected_sha, f"Submodule {sub_path} drifted: {parts[2]} != {expected_sha}")

    # Verify hero asset byte-for-byte + 49 Fluent SVG exact match with MAIN_K202_MERGED_HEAD
    hero_path = repo / "crates/michi-api/static/assets/michi-hero-cat.webp"
    require(hero_path.is_file(), "Missing michi-hero-cat.webp")
    hero_sha = sha256_file(hero_path)
    require(hero_sha == HERO_CAT_SHA256, f"michi-hero-cat.webp SHA-256 drifted: {hero_sha}")

    fluent_dir = repo / "crates/michi-api/static/assets/icons/fluent"
    svgs = sorted(fluent_dir.glob("*.svg"))
    require(len(svgs) == 49, f"Expected 49 Fluent SVGs, found {len(svgs)}")
    fluent_diff = git(
        repo,
        "diff",
        "--name-only",
        f"{MAIN_K202_MERGED_HEAD}..HEAD",
        "--",
        "crates/michi-api/static/assets/icons/fluent",
    )
    require(fluent_diff == "", f"Canonical Fluent SVG icons modified: {fluent_diff}")

    # Recursive zero-emoji + CSS hex-escape audit
    emoji_violations = {}
    for rel_root in (
        "crates/michi-api/static",
        "crates/michi-api/webui-css",
        "crates/michi-api/webui-js",
        "docs/webui-k21",
        "docs/interop/k21",
    ):
        root_dir = repo / rel_root
        if not root_dir.exists():
            continue
        for p in sorted(root_dir.rglob("*")):
            if not p.is_file() or p.suffix.lower() not in {".html", ".css", ".js", ".json", ".md", ".svg"}:
                continue
            hits = find_emoji_violations(
                p.read_text(encoding="utf-8"),
                check_css_escapes=(p.suffix.lower() == ".css"),
            )
            if hits:
                emoji_violations[str(p.relative_to(repo))] = hits[:5]
    require(not emoji_violations, f"Emoji violations detected: {emoji_violations}")

    # Verify summary.json + binding
    require(summary_path.is_file() and not summary_path.is_symlink(), f"Missing summary.json: {summary_path}")
    require(binding_path.is_file() and not binding_path.is_symlink(), f"Missing binding: {binding_path}")
    summary = json.loads(summary_path.read_text(encoding="utf-8"))
    summary_check = validate_summary_data(summary, summary_path.parent)
    binding = json.loads(binding_path.read_text(encoding="utf-8"))
    require(binding.get("schema") == "michi.webui.k21.execution_binding.v1", "Invalid binding schema")
    require(binding.get("head_commit") == head, "Binding head_commit mismatch")
    require(binding.get("head_tree") == tree, "Binding head_tree mismatch")
    require(binding.get("summary_sha256") == sha256_file(summary_path), "Binding summary_sha256 mismatch")

    r07_records = verify_r07_files(verify_files) if verify_files else {}
    r09_records = verify_r09_junit_files(verify_junit) if verify_junit else {}

    return {
        "schema": "michi.webui.k21.certification.v1",
        "mode": "development_main",
        "status": "PASS",
        "head_commit": head,
        "head_tree": tree,
        "base_commit": MAIN_K202_MERGED_HEAD,
        "ancestors_verified": ancestors_verified,
        "changed_files_count": len(changed_files),
        "changed_files": changed_files,
        "submodules_verified": EXPECTED_SUBMODULES,
        "hero_cat_sha256": hero_sha,
        "fluent_svg_count": len(svgs),
        "emoji_violations": 0,
        "k19_summary": summary_check,
        "r07_verified_artifacts": r07_records,
        "r09_verified_junit": r09_records,
    }


def run_self_test():
    """Explicit fail-closed negative controls (identical under python3 and python3 -O)."""
    # 1. Disallowed Rust, Cargo, submodule & prior certifier paths MUST be rejected
    for bad_path in (
        "crates/michi-api/src/routes/v1/stream.rs",
        "crates/michi-core/src/lib.rs",
        "Cargo.toml",
        "Cargo.lock",
        "vendor/michi-link",
        "vendor/michi-music-stream",
        "scripts/verify_webui_post_integration.py",
        "scripts/verify_webui_k201_integration.py",
        "scripts/verify_webui_k202_integration.py",
        "tests/e2e/test_r173_pairing_browser_e2e.py",
        "crates/michi-api/static/assets/michi-hero-cat.webp",
    ):
        require(not is_k21_authorized_path(bad_path), f"Self-test FAILED: allowed forbidden path {bad_path}")

    # 2. Explicitly authorized K21 paths MUST be accepted
    for good_path in (
        "crates/michi-api/src/server_caps.rs",
        "crates/michi-api/tests/api.rs",
        "crates/michi-api/static/index.html",
        "crates/michi-api/static/i18n/es.json",
        "scripts/verify_webui_k21_main.py",
        "tests/e2e/test_webui_k21_gates.py",
        "docs/webui-k21/K21_GATE_CROSSWALK.json",
    ):
        require(is_k21_authorized_path(good_path), f"Self-test FAILED: rejected valid path {good_path}")

    # 3. Emoji literal & CSS hex-escape detectors MUST fire
    require(bool(find_emoji_violations("hello \U0001F431 world")), "Self-test FAILED: missed literal emoji")
    require(
        bool(find_emoji_violations('content: "\\1F3A7";', check_css_escapes=True)),
        "Self-test FAILED: missed CSS hex escape emoji",
    )

    with tempfile.TemporaryDirectory() as td:
        tmp = pathlib.Path(td)

        # 4. R07 negative checks: missing, empty, malformed JSON MUST fail
        for bad_name, content in (("empty.json", ""), ("bad.json", "{not-json")):
            fp = tmp / bad_name
            fp.write_text(content, encoding="utf-8")
            failed = False
            try:
                verify_r07_files([fp])
            except CertError:
                failed = True
            require(failed, f"Self-test FAILED: R07 accepted invalid artifact {bad_name}")

        # 5. R09 negative checks: JUnit XML with skipped="1" or 0 tests MUST fail
        skip_xml = tmp / "skip.xml"
        skip_xml.write_text(
            '<testsuites><testsuite name="pytest" tests="2" failures="0" errors="0" skipped="1">'
            '<testcase classname="t" name="ok"/>'
            '<testcase classname="t" name="s"><skipped message="ffmpeg missing"/></testcase>'
            "</testsuite></testsuites>",
            encoding="utf-8",
        )
        failed = False
        try:
            verify_r09_junit_files([skip_xml])
        except CertError:
            failed = True
        require(failed, "Self-test FAILED: R09 accepted silent pytest.skip in JUnit XML")

        zero_xml = tmp / "zero.xml"
        zero_xml.write_text(
            '<testsuites><testsuite name="pytest" tests="0" failures="0" errors="0" skipped="0"/></testsuites>',
            encoding="utf-8",
        )
        failed = False
        try:
            verify_r09_junit_files([zero_xml])
        except CertError:
            failed = True
        require(failed, "Self-test FAILED: R09 accepted 0-test JUnit XML")

        ok_xml = tmp / "ok.xml"
        ok_xml.write_text(
            '<testsuites><testsuite name="pytest" tests="2" failures="0" errors="0" skipped="0">'
            '<testcase classname="t" name="a"/><testcase classname="t" name="b"/>'
            "</testsuite></testsuites>",
            encoding="utf-8",
        )
        res = verify_r09_junit_files([ok_xml])
        require(res["ok.xml"]["tests"] == 2 and res["ok.xml"]["skipped"] == 0, "Self-test FAILED on valid JUnit XML")

    print(
        json.dumps(
            {
                "schema": "michi.webui.k21.self_test.v1",
                "mode": "development_main",
                "status": "PASS",
                "optimize_flag": sys.flags.optimize,
            },
            indent=2,
        )
    )


def main() -> int:
    ap = argparse.ArgumentParser(description="WUI-K21 development_main certifier")
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("--repo", type=pathlib.Path)
    ap.add_argument("--summary", type=pathlib.Path)
    ap.add_argument("--binding", type=pathlib.Path)
    ap.add_argument("--write-binding", type=pathlib.Path)
    ap.add_argument("--expected-head")
    ap.add_argument("--expected-tree")
    ap.add_argument("--verify-files", nargs="*", type=pathlib.Path)
    ap.add_argument("--verify-junit", nargs="*", type=pathlib.Path)
    args = ap.parse_args()

    try:
        if args.self_test:
            run_self_test()
            return 0
        if args.write_binding:
            require(args.repo is not None and args.summary is not None, "--write-binding requires --repo and --summary")
            binding = write_binding(args.repo.resolve(), args.summary.resolve(), args.write_binding.resolve())
            print(json.dumps(binding, indent=2))
            return 0
        if args.verify_junit and not args.repo:
            out = verify_r09_junit_files([p.resolve() for p in args.verify_junit])
            print(json.dumps({"schema": "michi.webui.k21.r09_junit.v1", "status": "PASS", "junit": out}, indent=2))
            return 0
        if args.verify_files and not args.repo:
            out = verify_r07_files([p.resolve() for p in args.verify_files])
            print(json.dumps({"schema": "michi.webui.k21.r07_files.v1", "status": "PASS", "files": out}, indent=2))
            return 0
        require(
            args.repo is not None and args.summary is not None and args.binding is not None,
            "Verification requires --repo, --summary, and --binding",
        )
        cert = verify_repo(
            repo=args.repo.resolve(),
            summary_path=args.summary.resolve(),
            binding_path=args.binding.resolve(),
            expected_head=args.expected_head,
            expected_tree=args.expected_tree,
            verify_files=[p.resolve() for p in (args.verify_files or [])],
            verify_junit=[p.resolve() for p in (args.verify_junit or [])],
        )
        print(json.dumps(cert, indent=2))
        return 0
    except CertError as exc:
        print(f"CERTIFICATION FAILED: {exc}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
