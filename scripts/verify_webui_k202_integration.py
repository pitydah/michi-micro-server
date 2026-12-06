#!/usr/bin/env python3
"""Versioned WUI-K20.2 post-convergence provenance, asset canon & R07 artifact verifier (C02 / R07).

Preserves scripts/verify_webui_post_integration.py (K19/K20) and
scripts/verify_webui_k201_integration.py (K20.1) untouched. Enforces:
  - Exact K20.1 base ancestry (9e9ca6a15579634e9a01871d080a6f9d7e6d3fd6) and pinned main ancestry
  - Strict K20.2 path allowlist (including narrow hero-cat.css & R03 presentation test authorizations;
    forbidding Rust source edits, Cargo edits, submodule drift, and prior certifier edits)
  - Byte-for-byte preservation of michi-hero-cat.webp and all 49 canonical Fluent SVGs
  - Recursive zero-emoji + CSS hex-escape audit across served UI assets & K20.2/MS-PH10 docs
  - 48/48 K19 summary.json unique gate verification + log integrity + execution binding
  - R07 individual required artifact verification (existence, non-empty, JSON schema, SHA-256)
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

K201_BASE_COMMIT = "9e9ca6a15579634e9a01871d080a6f9d7e6d3fd6"
K201_BASE_TREE = "c1d306b1b9aaaf534efd04bcbf26251a274d5643"
PINNED_MAIN_COMMIT = "05f1835d93ebeb7bda481c3ea10604eb9c350f5f"
HERO_CAT_SHA256 = "e6f37d05ef747f5e1004cb14dc9b30e2c51b53d0ba0c0b1e3e63060a633b410d"

EXPECTED_SUBMODULES = {
    "vendor/michi-link": "c21692c8a47e6d141df8d3a26fed619a1cc531ff",
    "vendor/michi-music-stream": "c7b80f588369cb02179ebbc987944ff40eb9248b",
}

AUTHORIZED_K202_PATHS = frozenset({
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
    ".github/workflows/ci.yml",
    "scripts/verify_webui_k202_integration.py",
    "scripts/test_webui_k202_visual.py",
    "scripts/test_webui_qh_presentation_browser.py",
    "tests/e2e/test_webui_k202_gates.py",
    "tests/e2e/test_ms_ph10_pairing_recovery.py",
})

AUTHORIZED_K202_REGEXES = (
    re.compile(r"^crates/michi-api/static/i18n/(de|en|es|fr|it|ja|pt|ru|zh)\.json$"),
    re.compile(r"^docs/webui-k202/[A-Za-z0-9._/-]+$"),
    re.compile(r"^docs/interop/ms-ph10/[A-Za-z0-9._/-]+$"),
)

FORBIDDEN_PINNED_FILES = (
    "scripts/verify_webui_post_integration.py",
    "scripts/verify_webui_k201_integration.py",
    "tests/e2e/test_r173_pairing_browser_e2e.py",
    "crates/michi-api/static/assets/michi-hero-cat.webp",
)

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
    proc = subprocess.run(["git", "-C", str(repo), "merge-base", "--is-ancestor", anc, desc], capture_output=True)
    return proc.returncode == 0


def is_k202_authorized_path(rel: str) -> bool:
    if rel in FORBIDDEN_PINNED_FILES:
        return False
    if rel in AUTHORIZED_K202_PATHS:
        return True
    return any(rx.match(rel) for rx in AUTHORIZED_K202_REGEXES)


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


def write_binding(repo: pathlib.Path, summary_path: pathlib.Path, out_path: pathlib.Path) -> dict:
    require(not summary_path.is_symlink(), "Summary path cannot be a symlink")
    require(summary_path.is_file(), f"Missing summary: {summary_path}")
    head = git(repo, "rev-parse", "HEAD")
    tree = git(repo, "rev-parse", "HEAD^{tree}")
    status = git(repo, "status", "--porcelain=v1")
    require(status == "", f"Cannot bind dirty working tree:\n{status}")
    binding = {
        "schema": "michi.webui.k202.execution_binding.v1",
        "head_commit": head,
        "head_tree": tree,
        "base_commit": K201_BASE_COMMIT,
        "summary_sha256": sha256_file(summary_path),
    }
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(binding, indent=2) + "\n", encoding="utf-8")
    return binding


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


def verify_repo(
    repo: pathlib.Path,
    summary_path: pathlib.Path,
    binding_path: pathlib.Path,
    expected_head: str | None = None,
    expected_tree: str | None = None,
    verify_files: list[pathlib.Path] | None = None,
) -> dict:
    head = git(repo, "rev-parse", "HEAD")
    tree = git(repo, "rev-parse", "HEAD^{tree}")
    status = git(repo, "status", "--porcelain=v1")
    require(status == "", f"Working tree must be clean for certification:\n{status}")

    if expected_head:
        require(head == expected_head, f"HEAD mismatch: {head} != {expected_head}")
    if expected_tree:
        require(tree == expected_tree, f"Tree mismatch: {tree} != {expected_tree}")

    require(is_ancestor(repo, K201_BASE_COMMIT, head), f"HEAD does not descend from K20.1 base {K201_BASE_COMMIT}")
    require(is_ancestor(repo, PINNED_MAIN_COMMIT, head), f"HEAD does not descend from pinned main {PINNED_MAIN_COMMIT}")

    # Check K20.1..HEAD changed files against strict K20.2 allowlist
    changed_raw = git(repo, "diff", "--name-only", f"{K201_BASE_COMMIT}..HEAD")
    changed_files = [line.strip() for line in changed_raw.splitlines() if line.strip()]
    disallowed = [p for p in changed_files if not is_k202_authorized_path(p)]
    require(not disallowed, f"Disallowed paths modified relative to K20.1 base: {disallowed}")

    # Verify submodule gitlinks untouched
    for sub_path, expected_sha in EXPECTED_SUBMODULES.items():
        ls_out = git(repo, "ls-tree", "HEAD", sub_path)
        parts = ls_out.split()
        require(len(parts) >= 3 and parts[1] == "commit", f"Invalid submodule entry for {sub_path}: {ls_out}")
        require(parts[2] == expected_sha, f"Submodule {sub_path} drifted: {parts[2]} != {expected_sha}")

    # Verify hero asset byte-for-byte + 49 Fluent SVG exact match with K20.1 base
    hero_path = repo / "crates/michi-api/static/assets/michi-hero-cat.webp"
    require(hero_path.is_file(), "Missing michi-hero-cat.webp")
    hero_sha = sha256_file(hero_path)
    require(hero_sha == HERO_CAT_SHA256, f"michi-hero-cat.webp SHA-256 drifted: {hero_sha}")

    fluent_dir = repo / "crates/michi-api/static/assets/icons/fluent"
    svgs = sorted(fluent_dir.glob("*.svg"))
    require(len(svgs) == 49, f"Expected 49 Fluent SVGs, found {len(svgs)}")
    fluent_diff = git(repo, "diff", "--name-only", f"{K201_BASE_COMMIT}..HEAD", "--", "crates/michi-api/static/assets/icons/fluent")
    require(fluent_diff == "", f"Canonical Fluent SVG icons modified: {fluent_diff}")

    # Recursive zero-emoji + CSS escape audit
    emoji_violations = {}
    for rel_root in ("crates/michi-api/static", "crates/michi-api/webui-css", "crates/michi-api/webui-js", "docs/webui-k202", "docs/interop/ms-ph10"):
        root_dir = repo / rel_root
        if not root_dir.exists():
            continue
        for p in sorted(root_dir.rglob("*")):
            if not p.is_file() or p.suffix.lower() not in {".html", ".css", ".js", ".json", ".md", ".svg"}:
                continue
            hits = find_emoji_violations(p.read_text(encoding="utf-8"), check_css_escapes=(p.suffix.lower() == ".css"))
            if hits:
                emoji_violations[str(p.relative_to(repo))] = hits[:5]
    require(not emoji_violations, f"Emoji violations detected: {emoji_violations}")

    # Verify summary.json + binding
    require(summary_path.is_file() and not summary_path.is_symlink(), f"Missing summary.json: {summary_path}")
    require(binding_path.is_file() and not binding_path.is_symlink(), f"Missing binding: {binding_path}")
    summary = json.loads(summary_path.read_text(encoding="utf-8"))
    summary_check = validate_summary_data(summary, summary_path.parent)
    binding = json.loads(binding_path.read_text(encoding="utf-8"))
    require(binding.get("schema") == "michi.webui.k202.execution_binding.v1", "Invalid binding schema")
    require(binding.get("head_commit") == head, "Binding head_commit mismatch")
    require(binding.get("head_tree") == tree, "Binding head_tree mismatch")
    require(binding.get("summary_sha256") == sha256_file(summary_path), "Binding summary_sha256 mismatch")

    r07_records = verify_r07_files(verify_files) if verify_files else {}

    return {
        "schema": "michi.webui.k202.certification.v1",
        "status": "PASS",
        "head_commit": head,
        "head_tree": tree,
        "base_commit": K201_BASE_COMMIT,
        "changed_files_count": len(changed_files),
        "changed_files": changed_files,
        "submodules_verified": EXPECTED_SUBMODULES,
        "hero_cat_sha256": hero_sha,
        "fluent_svg_count": len(svgs),
        "emoji_violations": 0,
        "k19_summary": summary_check,
        "r07_verified_artifacts": r07_records,
    }


def run_self_test():
    """Explicit fail-closed negative controls (identical under python3 and python3 -O)."""
    # 1. Disallowed Rust & prior certifier paths MUST be rejected
    for bad_path in (
        "crates/michi-api/src/routes/v1/pair.rs",
        "Cargo.toml",
        "vendor/michi-link",
        "scripts/verify_webui_post_integration.py",
        "scripts/verify_webui_k201_integration.py",
        "tests/e2e/test_r173_pairing_browser_e2e.py",
        "crates/michi-api/static/assets/michi-hero-cat.webp",
    ):
        require(not is_k202_authorized_path(bad_path), f"Self-test failed: allowed forbidden path {bad_path}")

    # 2. Authorized K20.2 paths MUST be accepted
    for good_path in (
        "crates/michi-api/static/hero-cat.css",
        "crates/michi-api/webui-js/08-link.js",
        "docs/webui-k202/K202_VISUAL_DECISIONS.md",
        "docs/interop/ms-ph10/MS_PH10_TRIAGE.json",
        "scripts/verify_webui_k202_integration.py",
        "tests/e2e/test_ms_ph10_pairing_recovery.py",
    ):
        require(is_k202_authorized_path(good_path), f"Self-test failed: rejected valid path {good_path}")

    # 3. Emoji literal & CSS hex escape MUST be detected
    require(bool(find_emoji_violations("cat \U0001F431")), "Self-test failed: literal emoji not detected")
    require(bool(find_emoji_violations('content: "\\1F3A7";', check_css_escapes=True)), "Self-test failed: CSS escape emoji not detected")
    require(not find_emoji_violations("東京音階 Canción Acústica — ·"), "Self-test failed: false positive on CJK/accents")

    # 4. Summary validation rejects missing gates, duplicates, and non-zero rc
    with tempfile.TemporaryDirectory(prefix="k202_cert_selftest_") as td:
        tdir = pathlib.Path(td)
        # Missing gate (47 instead of 48)
        rejected = False
        try:
            validate_summary_data({"results": [{"gate": f"g{i}", "status": "PASS", "exit_code": 0} for i in range(47)]}, tdir)
        except CertError:
            rejected = True
        require(rejected, "Self-test failed: 47-gate summary accepted")

        # Duplicate gate (48 entries, 47 unique)
        rejected = False
        try:
            rows = [{"gate": f"g{i}", "status": "PASS", "exit_code": 0} for i in range(47)] + [{"gate": "g0", "status": "PASS", "exit_code": 0}]
            validate_summary_data({"results": rows}, tdir)
        except CertError:
            rejected = True
        require(rejected, "Self-test failed: duplicate gate accepted")

        # Failed gate (exit_code=1)
        rejected = False
        try:
            rows = [{"gate": f"g{i}", "status": "PASS", "exit_code": 0} for i in range(47)] + [{"gate": "g47", "status": "FAIL", "exit_code": 1}]
            validate_summary_data({"results": rows}, tdir)
        except CertError:
            rejected = True
        require(rejected, "Self-test failed: failed exit_code=1 gate accepted")

        # Tampered log SHA-256 rejected
        tamper_log = tdir / "g0.log"
        tamper_log.write_text("tampered", encoding="utf-8")
        rejected = False
        try:
            rows = [{"gate": "g0", "status": "PASS", "exit_code": 0, "log": "g0.log", "log_sha256": "0" * 64}] + [
                {"gate": f"g{i}", "status": "PASS", "exit_code": 0} for i in range(1, 48)
            ]
            validate_summary_data({"results": rows}, tdir)
        except CertError:
            rejected = True
        require(rejected, "Self-test failed: tampered log SHA-256 accepted")

        # R07 artifact verifier rejects missing, empty, and malformed JSON files
        missing_rejected = False
        try:
            verify_r07_files([tdir / "does_not_exist.json"])
        except CertError:
            missing_rejected = True
        require(missing_rejected, "Self-test failed: missing R07 artifact accepted")

        empty_file = tdir / "empty.json"
        empty_file.write_text("", encoding="utf-8")
        empty_rejected = False
        try:
            verify_r07_files([empty_file])
        except CertError:
            empty_rejected = True
        require(empty_rejected, "Self-test failed: empty R07 artifact accepted")

        bad_json = tdir / "bad.json"
        bad_json.write_text("{not json", encoding="utf-8")
        bad_json_rejected = False
        try:
            verify_r07_files([bad_json])
        except CertError:
            bad_json_rejected = True
        require(bad_json_rejected, "Self-test failed: malformed JSON R07 artifact accepted")

        good_json = tdir / "good.json"
        good_json.write_text(json.dumps({"ok": True}), encoding="utf-8")
        rec = verify_r07_files([good_json])
        require("good.json" in rec and rec["good.json"]["size_bytes"] > 0, "Self-test failed: valid JSON rejected")

    print("PASS: verify_webui_k202_integration.py --self-test (all negative controls verified, -O safe)")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--self-test", action="store_true")
    ap.add_argument("--repo", default=str(pathlib.Path(__file__).resolve().parents[1]))
    ap.add_argument("--summary")
    ap.add_argument("--write-binding")
    ap.add_argument("--binding")
    ap.add_argument("--expected-head")
    ap.add_argument("--expected-tree")
    ap.add_argument("--verify-files", nargs="*", default=[])
    args = ap.parse_args()

    if args.self_test:
        run_self_test()
        return

    repo = pathlib.Path(args.repo).resolve()
    if args.write_binding:
        require(bool(args.summary), "--write-binding requires --summary")
        binding = write_binding(repo, pathlib.Path(args.summary), pathlib.Path(args.write_binding))
        print(json.dumps(binding, indent=2))
        return

    if args.verify_files and not args.summary and not args.binding:
        rec = verify_r07_files([pathlib.Path(p) for p in args.verify_files])
        print(json.dumps({"schema": "michi.webui.k202.r07_preupload.v1", "status": "PASS", "files": rec}, indent=2))
        return

    require(bool(args.summary) and bool(args.binding), "Certification requires --summary and --binding")
    report = verify_repo(
        repo=repo,
        summary_path=pathlib.Path(args.summary),
        binding_path=pathlib.Path(args.binding),
        expected_head=args.expected_head,
        expected_tree=args.expected_tree,
        verify_files=[pathlib.Path(p) for p in args.verify_files] if args.verify_files else None,
    )
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    try:
        main()
    except CertError as exc:
        print(f"CERTIFICATION FAIL: {exc}", file=sys.stderr)
        sys.exit(1)
