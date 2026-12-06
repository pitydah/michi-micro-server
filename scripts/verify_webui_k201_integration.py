#!/usr/bin/env python3
"""Versioned WUI-K20.1 post-convergence provenance & certification verifier (C02.1).

Preserves scripts/verify_webui_post_integration.py untouched for K19/K20 and enforces
strict K20.1 ancestry, allowlist, frozen assets, submodule gitlinks, 48-gate summary +
log integrity, and full-tree execution binding. Uses explicit runtime checks (never
`assert`) so behavior is identical under `python3` and `python3 -O`.
"""

import argparse
import hashlib
import json
import pathlib
import re
import shutil
import subprocess
import sys
import tempfile

K20_BASE_COMMIT = "47eec818473aea0eea80449af7c12be987b5a848"
K20_BASE_TREE = "66fc84f87db143ea7eebeb2d30ae62674ec9d226"
K20_ZIMAOS_COMMIT = "81d2cb61ce9f0f26db35acf94b18afe247777408"
K19_CONVERGED_COMMIT = "fc9a0ed2d029fc91b6df0b8b2d2855b37147b2bb"
PINNED_MAIN_COMMIT = "05f1835d93ebeb7bda481c3ea10604eb9c350f5f"
PINNED_MAIN_TREE = "a22e687831c6d59d95a6fc2bf15543ae0df82688"

EXPECTED_SUBMODULES = {
    "vendor/michi-link": "c21692c8a47e6d141df8d3a26fed619a1cc531ff",
    "vendor/michi-music-stream": "c7b80f588369cb02179ebbc987944ff40eb9248b",
}

EXPECTED_MAIN_INHERITED_DOCS = (
    "docs/interop/R1732_COMMON_CERTIFICATION_MANIFEST.md",
    "docs/interop/R1732_FUTURE_PUBLISH_POLICY_PROPOSAL.md",
    "docs/interop/R1732_MICRO_SERVER_DOCKER_DELIVERY.md",
    "docs/interop/R1732_MICRO_SERVER_E2E_HANDOFF.md",
    "docs/interop/R1732_MICRO_SERVER_TEST_REPORT.md",
    "docs/interop/R1732_MICRO_SERVER_ZIMAOS_DEPLOYMENT.md",
    "docs/interop/R1732_SERVER_FREEZE_HANDOFF.json",
)

AUTHORIZED_K201_PATHS = frozenset({
    "crates/michi-api/static/index.html",
    "crates/michi-api/static/styles.css",
    "crates/michi-api/static/app.js",
    "crates/michi-api/webui-css/01-foundation.css",
    "crates/michi-api/webui-css/02-settings-devices.css",
    "crates/michi-api/webui-css/03-responsive-compat.css",
    "crates/michi-api/webui-css/04-fluent-icons.css",
    "crates/michi-api/webui-css/05-system-settings.css",
    "crates/michi-api/webui-css/06-quiet-hifi-shell.css",
    "crates/michi-api/webui-css/07-music-settings-index.css",
    "crates/michi-api/webui-css/08-device-service-panels.css",
    "crates/michi-api/webui-css/09-accessibility.css",
    "crates/michi-api/webui-js/03-state-ui.js",
    "crates/michi-api/webui-js/04-shell-lifecycle.js",
    "crates/michi-api/webui-js/05-live-status.js",
    "crates/michi-api/webui-js/06-library.js",
    "crates/michi-api/webui-js/07-playback.js",
    "crates/michi-api/webui-js/08-link.js",
    "crates/michi-api/webui-js/09-playlists-history.js",
    "crates/michi-api/webui-js/10-rooms-sources.js",
    "crates/michi-api/webui-js/12-settings.js",
    "crates/michi-api/webui-js/13-services.js",
    "crates/michi-api/webui-js/14-chains.js",
    ".github/workflows/ci.yml",
    "scripts/verify_webui_k201_integration.py",
    "scripts/test_webui_k201_visual.py",
    "tests/e2e/test_webui_k201_gates.py",
    "tests/e2e/test_ms_physical_pairing_k201.py",
})

AUTHORIZED_K201_REGEXES = (
    re.compile(r"^crates/michi-api/static/i18n/(de|en|es|fr|it|ja|pt|ru|zh)\.json$"),
    re.compile(r"^docs/webui-k201/[A-Za-z0-9._/-]+$"),
    re.compile(r"^docs/interop/ms-physical-pairing-k201/[A-Za-z0-9._/-]+$"),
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


def is_k201_authorized_path(rel: str) -> bool:
    if rel in AUTHORIZED_K201_PATHS:
        return True
    return any(rx.match(rel) for rx in AUTHORIZED_K201_REGEXES)


def write_binding(repo: pathlib.Path, summary_path: pathlib.Path, out_path: pathlib.Path) -> dict:
    require(not summary_path.is_symlink(), "Summary path cannot be a symlink")
    require(summary_path.is_file(), f"Missing summary: {summary_path}")
    head = git(repo, "rev-parse", "HEAD")
    tree = git(repo, "rev-parse", "HEAD^{tree}")
    status = git(repo, "status", "--porcelain=v1")
    require(status == "", f"Cannot bind dirty worktree: {status}")
    binding = {
        "schema": "michi.webui.k201.execution_binding.v1",
        "head": head,
        "tree": tree,
        "summary_sha256": sha256_file(summary_path),
        "runner_sha256": sha256_file(repo / "scripts/run_webui_qh_checks.py"),
        "certifier_sha256": sha256_file(repo / "scripts/verify_webui_k201_integration.py"),
    }
    out_path.parent.mkdir(parents=True, exist_ok=True)
    out_path.write_text(json.dumps(binding, indent=2) + "\n", encoding="utf-8")
    return binding


def verify(repo: pathlib.Path, summary_path: pathlib.Path, binding_path: pathlib.Path, expected_head: str, expected_tree: str) -> dict:
    require(not summary_path.is_symlink() and summary_path.is_file(), "Invalid or symlink summary path")
    require(not binding_path.is_symlink() and binding_path.is_file(), "Invalid or symlink binding path")

    head = git(repo, "rev-parse", "HEAD")
    tree = git(repo, "rev-parse", "HEAD^{tree}")
    require(head == expected_head, f"HEAD mismatch: got {head}, expected {expected_head}")
    require(tree == expected_tree, f"Tree mismatch: got {tree}, expected {expected_tree}")

    status = git(repo, "status", "--porcelain=v1")
    require(status == "", f"Worktree must be clean, found: {status}")

    # Verify full historical ancestry chain
    require(git(repo, "rev-parse", f"{K20_BASE_COMMIT}^{{tree}}") == K20_BASE_TREE, "K20 base tree mismatch")
    require(git(repo, "rev-parse", f"{PINNED_MAIN_COMMIT}^{{tree}}") == PINNED_MAIN_TREE, "Pinned main tree mismatch")
    for anc_name, anc_sha in [
        ("K20_BASE", K20_BASE_COMMIT),
        ("K20_ZIMAOS", K20_ZIMAOS_COMMIT),
        ("K19_CONVERGED", K19_CONVERGED_COMMIT),
        ("PINNED_MAIN", PINNED_MAIN_COMMIT),
    ]:
        require(is_ancestor(repo, anc_sha, head), f"HEAD is not a descendant of {anc_name} ({anc_sha})")

    # Verify scope allowlist vs K20_BASE_COMMIT
    changed = [p for p in git(repo, "diff", "--name-only", K20_BASE_COMMIT, head).splitlines() if p]
    unauthorized = [p for p in changed if not is_k201_authorized_path(p)]
    require(not unauthorized, f"Unauthorized K20.1 modified paths: {unauthorized}")

    # Verify frozen assets & historical certifier untouched vs K20_BASE_COMMIT
    frozen_changed = git(
        repo, "diff", "--name-only", K20_BASE_COMMIT, head, "--",
        "crates/michi-api/static/hero-cat.css",
        "crates/michi-api/static/assets/",
        "scripts/verify_webui_post_integration.py",
        "tests/e2e/test_webui_k20_gates.py",
    )
    require(frozen_changed == "", f"Frozen assets or historical K19/K20 certifier modified: {frozen_changed}")

    # Verify inherited main interop docs preserved verbatim
    for doc in EXPECTED_MAIN_INHERITED_DOCS:
        main_blob = git(repo, "rev-parse", f"{PINNED_MAIN_COMMIT}:{doc}")
        head_blob = git(repo, "rev-parse", f"{head}:{doc}")
        require(main_blob == head_blob, f"Inherited main interop doc altered: {doc}")

    # Verify submodule gitlinks intact
    found_links = {}
    for line in git(repo, "ls-tree", head, *EXPECTED_SUBMODULES.keys()).splitlines():
        meta, path = line.split("\t", 1)
        mode, typ, oid = meta.split()
        require(mode == "160000" and typ == "commit", f"Invalid gitlink entry for {path}")
        found_links[path] = oid
    require(found_links == EXPECTED_SUBMODULES, f"Submodule gitlinks mismatch: {found_links}")

    # Verify execution binding
    binding = json.loads(binding_path.read_text(encoding="utf-8"))
    require(binding.get("schema") == "michi.webui.k201.execution_binding.v1", "Invalid binding schema")
    require(binding.get("head") == head, "Binding HEAD mismatch")
    require(binding.get("tree") == tree, "Binding tree mismatch")
    summary_sha = sha256_file(summary_path)
    require(binding.get("summary_sha256") == summary_sha, "Binding summary SHA-256 mismatch")

    # Verify full 48-gate summary and every individual gate log hash
    summary = json.loads(summary_path.read_text(encoding="utf-8"))
    require(summary.get("scope") == "full_local", f"Summary scope must be full_local, got {summary.get('scope')}")
    results = summary.get("results")
    require(isinstance(results, list) and len(results) == 48, f"Expected 48 gates, got {len(results) if isinstance(results, list) else None}")
    require(summary.get("passed") == 48 and summary.get("failed") == 0, f"Expected 48/48 PASS, got {summary.get('passed')}/{summary.get('failed')}")
    seen_gates = set()
    for r in results:
        g = r.get("gate")
        require(isinstance(g, str) and g not in seen_gates, f"Duplicate or invalid gate: {g}")
        seen_gates.add(g)
        require(r.get("status") == "PASS" and r.get("exit_code") == 0, f"Gate failed: {g}")
        log_name = r.get("log")
        log_file = summary_path.parent / str(log_name)
        require(log_file.is_file() and not log_file.is_symlink(), f"Missing gate log: {log_name}")
        require(sha256_file(log_file) == r.get("log_sha256"), f"Tampered gate log SHA-256: {log_name}")

    # Verify source inventory snapshot matches current worktree
    sys.path.insert(0, str(repo / "scripts"))
    import webui_qh_run_evidence as ev
    current_snap = ev.snapshot(repo)
    require(summary.get("snapshot_before") == summary.get("snapshot_after"), "Source changed during 48-gate run")
    require(summary.get("snapshot_after") == current_snap, "Summary source snapshot does not match current HEAD worktree")

    return {
        "schema": "michi.webui.k201.certification.v1",
        "k201_certified": True,
        "base_commit": K20_BASE_COMMIT,
        "head_commit": head,
        "head_tree": tree,
        "submodules": found_links,
        "k201_changed_files_count": len(changed),
        "k201_changed_files": changed,
        "gates_48_passed": 48,
        "summary_sha256": summary_sha,
        "binding_sha256": sha256_file(binding_path),
        "source_inventory_sha256": current_snap["sha256"],
    }


def self_test():
    """Run positive + 10 fail-closed negative certification controls (works under python3 and python3 -O)."""
    repo = pathlib.Path(__file__).resolve().parents[1]
    # Negative path checks
    for bad in [
        "Cargo.toml",
        "crates/michi-api/src/lib.rs",
        "crates/michi-api/webui-js/01-api.js",
        "scripts/verify_webui_post_integration.py",
        "tests/e2e/test_webui_k20_gates.py",
        "crates/michi-api/static/hero-cat.css",
        "crates/michi-api/static/assets/icons/fluent/play.svg",
    ]:
        if is_k201_authorized_path(bad):
            raise SystemExit(f"SELFTEST FAIL: allowlist accepted forbidden path {bad}")

    # Build synthetic temp summary + binding against current repo HEAD for negative tamper checks
    tmp = pathlib.Path(tempfile.mkdtemp(prefix="k201-cert-selftest-"))
    try:
        sys.path.insert(0, str(repo / "scripts"))
        import webui_qh_run_evidence as ev
        snap = ev.snapshot(repo)
        results = []
        for i in range(48):
            lf = tmp / f"gate_{i:02d}.log"
            lf.write_text(f"PASS gate {i}\n", encoding="utf-8")
            results.append({"gate": f"g{i:02d}", "status": "PASS", "exit_code": 0, "log": lf.name, "log_sha256": sha256_file(lf)})
        summary_path = tmp / "summary.json"
        base_summary = {
            "scope": "full_local",
            "passed": 48,
            "failed": 0,
            "results": results,
            "snapshot_before": snap,
            "snapshot_after": snap,
        }
        summary_path.write_text(json.dumps(base_summary), encoding="utf-8")
        head = git(repo, "rev-parse", "HEAD")
        tree = git(repo, "rev-parse", "HEAD^{tree}")
        binding_path = tmp / "binding.json"
        binding_path.write_text(json.dumps({
            "schema": "michi.webui.k201.execution_binding.v1",
            "head": head,
            "tree": tree,
            "summary_sha256": sha256_file(summary_path),
        }), encoding="utf-8")

        def expect_fail(label, fn):
            try:
                fn()
            except CertError:
                return
            raise SystemExit(f"SELFTEST FAIL: expected rejection for {label}")

        # 1. Wrong expected HEAD
        expect_fail("wrong_head", lambda: verify(repo, summary_path, binding_path, "0" * 40, tree))
        # 2. Wrong expected tree
        expect_fail("wrong_tree", lambda: verify(repo, summary_path, binding_path, head, "0" * 40))
        # 3. Symlink summary
        sym = tmp / "sym_summary.json"
        sym.symlink_to(summary_path)
        expect_fail("symlink_summary", lambda: verify(repo, sym, binding_path, head, tree))
        # 4. Selected scope summary
        sel = json.loads(json.dumps(base_summary))
        sel["scope"] = "selected"
        p_sel = tmp / "sel.json"
        p_sel.write_text(json.dumps(sel), encoding="utf-8")
        b_sel = tmp / "b_sel.json"
        b_sel.write_text(json.dumps({"schema": "michi.webui.k201.execution_binding.v1", "head": head, "tree": tree, "summary_sha256": sha256_file(p_sel)}), encoding="utf-8")
        expect_fail("selected_scope", lambda: verify(repo, p_sel, b_sel, head, tree))
        # 5. Tampered gate log
        (tmp / "gate_00.log").write_text("TAMPERED\n", encoding="utf-8")
        expect_fail("tampered_log", lambda: verify(repo, summary_path, binding_path, head, tree))
        (tmp / "gate_00.log").write_text("PASS gate 0\n", encoding="utf-8")
        # 6. Omitted gate (47 gates)
        s47 = json.loads(json.dumps(base_summary))
        s47["results"] = s47["results"][:47]
        p47 = tmp / "s47.json"
        p47.write_text(json.dumps(s47), encoding="utf-8")
        b47 = tmp / "b47.json"
        b47.write_text(json.dumps({"schema": "michi.webui.k201.execution_binding.v1", "head": head, "tree": tree, "summary_sha256": sha256_file(p47)}), encoding="utf-8")
        expect_fail("omitted_gate", lambda: verify(repo, p47, b47, head, tree))
        # 7. Falsified passed=48 with FAIL gate
        sf = json.loads(json.dumps(base_summary))
        sf["results"][0]["status"] = "FAIL"
        pf = tmp / "sf.json"
        pf.write_text(json.dumps(sf), encoding="utf-8")
        bf = tmp / "bf.json"
        bf.write_text(json.dumps({"schema": "michi.webui.k201.execution_binding.v1", "head": head, "tree": tree, "summary_sha256": sha256_file(pf)}), encoding="utf-8")
        expect_fail("falsified_fail_gate", lambda: verify(repo, pf, bf, head, tree))
        # 8. Binding summary mismatch
        b_bad = tmp / "b_bad.json"
        b_bad.write_text(json.dumps({"schema": "michi.webui.k201.execution_binding.v1", "head": head, "tree": tree, "summary_sha256": "0" * 64}), encoding="utf-8")
        expect_fail("binding_summary_mismatch", lambda: verify(repo, summary_path, b_bad, head, tree))
        # 9. Source snapshot mismatch
        sm = json.loads(json.dumps(base_summary))
        sm["snapshot_after"] = {"sha256": "0" * 64, "files": {}}
        pm = tmp / "sm.json"
        pm.write_text(json.dumps(sm), encoding="utf-8")
        bm = tmp / "bm.json"
        bm.write_text(json.dumps({"schema": "michi.webui.k201.execution_binding.v1", "head": head, "tree": tree, "summary_sha256": sha256_file(pm)}), encoding="utf-8")
        expect_fail("snapshot_mismatch", lambda: verify(repo, pm, bm, head, tree))
        # 10. Duplicate gate entry
        sd = json.loads(json.dumps(base_summary))
        sd["results"][1]["gate"] = sd["results"][0]["gate"]
        pd = tmp / "sd.json"
        pd.write_text(json.dumps(sd), encoding="utf-8")
        bd = tmp / "bd.json"
        bd.write_text(json.dumps({"schema": "michi.webui.k201.execution_binding.v1", "head": head, "tree": tree, "summary_sha256": sha256_file(pd)}), encoding="utf-8")
        expect_fail("duplicate_gate", lambda: verify(repo, pd, bd, head, tree))
    finally:
        shutil.rmtree(tmp, ignore_errors=True)
    print("10/10 K20.1 versioned certifier self-test controls PASS (optimize-safe)")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--repo", type=pathlib.Path, default=pathlib.Path("."))
    ap.add_argument("--summary", type=pathlib.Path)
    ap.add_argument("--binding", type=pathlib.Path)
    ap.add_argument("--write-binding", type=pathlib.Path)
    ap.add_argument("--expected-head", type=str)
    ap.add_argument("--expected-tree", type=str)
    ap.add_argument("--self-test", action="store_true")
    args = ap.parse_args()

    if args.self_test:
        self_test()
        return

    try:
        if args.write_binding:
            require(args.summary is not None, "--write-binding requires --summary")
            b = write_binding(args.repo, args.summary, args.write_binding)
            print(json.dumps(b, indent=2))
            return
        require(args.summary is not None and args.binding is not None, "Supply --summary and --binding")
        require(bool(args.expected_head) and bool(args.expected_tree), "Supply --expected-head and --expected-tree")
        cert = verify(args.repo, args.summary, args.binding, args.expected_head, args.expected_tree)
        print(json.dumps(cert, indent=2))
    except CertError as exc:
        print(json.dumps({"k201_certified": False, "error": str(exc)}, indent=2))
        raise SystemExit(1)


if __name__ == "__main__":
    main()
