#!/usr/bin/env python3
"""WUI-HANDOFF-04 Post-Integration Certification Verifier (FG03).

Read-only Git + 48-gate regression evidence verifier for corrected integration
commits descended from the exact certified K19 patch commit (59b3b0c4), as well
as convergence merges with a cryptographically pinned main reference.

Guarantees & honest scope:
- Preserves verify_webui_qh_promotion.py constants and the 48-gate contract intact.
- Enforces explicit pinned main provenance for `main_merge_candidate` mode.
- Enforces an explicit authorized post-patch path manifest (no broad wildcards),
  separating authentic main-inherited changes from post-patch WebUI fixes and
  rejecting out-of-scope or protected-interop changes.
- Supports full-tree execution binding (`--run-and-certify` / `--binding`) so a
  summary from another commit with an identical partial snapshot (e.g. `apps/` or
  `Dockerfile` changed) is rejected.
- Uses explicit ValueError checks (never `assert`), safe under `python3 -O`.
- Not a cryptographic signature or defense against a compromised host.
"""
import argparse
import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path

from run_webui_qh_checks import build_tasks
from verify_webui_qh_promotion import (
    BASE,
    BASE_TREE,
    check_objects,
    git,
    git_env,
    require,
    rev,
    sha256,
    tree_entries,
    verify_worktree,
)
from webui_qh_run_evidence import digest, snapshot

PATCH_COMMIT = '59b3b0c4037a14648909dc15f76998e5f5453284'
PATCH_TREE = '1c8091a813cac8c0921d2c384f655c024eed024e'
PINNED_MAIN = '05f1835d93ebeb7bda481c3ea10604eb9c350f5f'
PINNED_MAIN_TREE = 'a22e687831c6d59d95a6fc2bf15543ae0df82688'

# Explicit, audited manifest of paths authorized to differ from 59b3b0c4
# during WebUI post-integration certification (zero broad directory wildcards).
AUTHORIZED_POST_PATCH_PATHS = frozenset({
    # H05 Rust formatting (3 pure rustfmt + 1 clippy::collapsible_if in settings.rs)
    'crates/michi-api/src/lib.rs',
    'crates/michi-api/src/routes/v1/settings.rs',
    'crates/michi-api/src/scrobble.rs',
    'crates/michi-api/src/sync_peer_transport.rs',
    # H05 / WUI-02 Rust WebUI tests
    'crates/michi-api/tests/api.rs',
    'crates/michi-api/tests/web_ui_integrity_tests.rs',
    # H06 / FC02 / FG04 / K20 WebUI HTML/CSS/JS fixes + deterministically assembled bundles
    'crates/michi-api/static/index.html',
    'crates/michi-api/static/styles.css',
    'crates/michi-api/webui-css/01-foundation.css',
    'crates/michi-api/webui-css/02-settings-devices.css',
    'crates/michi-api/webui-css/04-fluent-icons.css',
    'crates/michi-api/webui-css/06-quiet-hifi-shell.css',
    'crates/michi-api/webui-css/07-music-settings-index.css',
    'crates/michi-api/webui-css/08-device-service-panels.css',
    'crates/michi-api/webui-js/03-state-ui.js',
    'crates/michi-api/webui-js/04-shell-lifecycle.js',
    'crates/michi-api/webui-js/05-live-status.js',
    'crates/michi-api/webui-js/06-library.js',
    'crates/michi-api/webui-js/07-playback.js',
    'crates/michi-api/webui-js/12-settings.js',
    'crates/michi-api/static/app.js',
    # WebUI E2E, historical parity, init recovery, independent rate-limit & K20 tests/docs
    'tests/e2e/test_r173_pairing_browser_e2e.py',
    'tests/e2e/test_webui_browser_e2e.py',
    'tests/e2e/test_webui_early_login_and_guards.py',
    'tests/e2e/test_webui_functional_conformance.py',
    'tests/e2e/test_webui_historical_parity.mjs',
    'tests/e2e/test_webui_init_recovery.mjs',
    'tests/e2e/test_webui_login_rate_limit.py',
    'tests/e2e/test_webui_k20_gates.py',
    'scripts/test_webui_k20_visual.py',
    'docs/webui-k20/K20_LEDGER.json',
    'docs/webui-k20/K20_LEDGER.md',
    'docs/webui-k20/OUT_OF_SCOPE.md',
    # Post-integration certifier & CI workflow integration
    'scripts/verify_webui_post_integration.py',
    '.github/workflows/ci.yml',
})

# Interoperability / security / protocol areas strictly forbidden in post-patch WebUI changes.
PROTECTED_INTEROP_PREFIXES = (
    'vendor/',
    'crates/michi-link/',
    'crates/michi-security/',
    'crates/michi-connect/',
    'crates/michi-receivers/',
    'crates/michi-api/src/aircat',
    'crates/michi-api/src/home_',
    'crates/michi-api/src/ws.rs',
    'crates/michi-api/src/sse',
    'crates/michi-api/src/routes/v1/pairing',
    'crates/michi-api/src/routes/v1/home',
    'crates/michi-api/src/routes/v1/aircat',
)


def is_ancestor(repo, ancestor, descendant):
    p = subprocess.run(
        ['git', '-C', str(repo), 'merge-base', '--is-ancestor', ancestor, descendant],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        env=git_env(),
        check=False,
    )
    return p.returncode == 0


def parent_commits(repo, commit):
    line = git(repo, 'rev-list', '--parents', '-n', '1', commit).decode().strip()
    parts = line.split()
    return parts[1:] if len(parts) > 1 else []


def gitlinks(entries):
    return {path: oid for path, (mode, oid) in entries.items() if mode == '160000'}


def runner_hashes(repo):
    runner = Path(repo) / 'scripts/run_webui_qh_checks.py'
    helper = Path(repo) / 'scripts/webui_qh_run_evidence.py'
    return {
        'runner_sha256': sha256(runner.read_bytes()) if runner.is_file() else None,
        'evidence_helper_sha256': sha256(helper.read_bytes()) if helper.is_file() else None,
    }


def verify_post_integration_summary(repo, summary):
    summary = Path(summary)
    require(not summary.is_symlink() and summary.is_file(), 'Summary must be a regular file')
    summary = summary.resolve(strict=True)
    raw = summary.read_bytes()
    report = json.loads(raw.decode('utf-8'))
    require(isinstance(report, dict), 'Summary payload must be a JSON object')
    for required_key in (
        'scope', 'gate_inventory', 'total', 'passed',
        'results', 'snapshot_before', 'snapshot_after',
    ):
        require(required_key in report, 'Incomplete summary: missing ' + required_key)

    expected = list(build_tasks())
    require(len(expected) == 48, f'Unexpected gate inventory size ({len(expected)} != 48)')

    results = report.get('results')
    require(isinstance(results, list), 'Incomplete summary: results must be a list')
    names = [r.get('gate') if isinstance(r, dict) else None for r in results]
    require(len(set(names)) == len(names), 'Duplicate gate detected in summary results')
    require(
        report.get('scope') == 'full_local'
        and names == expected
        and report.get('gate_inventory') == expected,
        'Incomplete or selected gate inventory',
    )
    require(
        report.get('total') == len(expected)
        and report.get('passed') == len(expected),
        'Gate count mismatch',
    )
    logs_dir = summary.parent
    for r in results:
        name = r.get('gate')
        require(r.get('status') == 'PASS' and r.get('exit_code') == 0, 'Gate not passed: ' + str(name))
        log_path = logs_dir / (name + '.log')
        require(not log_path.is_symlink() and log_path.is_file(), 'Log missing: ' + str(name))
        require(digest(log_path.read_bytes()) == r.get('log_sha256'), 'Log changed: ' + str(name))

    current = snapshot(repo)
    require(
        report.get('snapshot_before') == current and report.get('snapshot_after') == current,
        'Source inventory changed or does not match current HEAD worktree',
    )
    return {
        'gates': len(expected),
        'summary_sha256': sha256(raw),
        'source_inventory_sha256': current['sha256'],
        'source_inventory_files': len(current['files']),
    }


def verify_binding(binding_path, *, head_commit, head_tree, summary_sha256, source_inventory_sha256, head_links, r_hashes):
    bp = Path(binding_path)
    require(not bp.is_symlink() and bp.is_file(), 'Binding file must be a regular file')
    data = json.loads(bp.read_bytes().decode('utf-8'))
    require(isinstance(data, dict), 'Binding payload must be a JSON object')
    require(data.get('schema') == 'michi.webui.execution_binding.v1', 'Invalid execution binding schema')
    require(data.get('head_commit') == head_commit, 'Execution binding commit mismatch (evidence from another revision)')
    require(data.get('head_tree') == head_tree, 'Execution binding full tree mismatch (partial snapshot replay rejected)')
    require(data.get('summary_sha256') == summary_sha256, 'Execution binding summary_sha256 mismatch')
    require(data.get('source_inventory_sha256') == source_inventory_sha256, 'Execution binding source_inventory_sha256 mismatch')
    require(data.get('gitlinks') == head_links, 'Execution binding gitlinks mismatch')
    require(data.get('runner_sha256') == r_hashes['runner_sha256'], 'Execution binding runner_sha256 mismatch')
    require(data.get('evidence_helper_sha256') == r_hashes['evidence_helper_sha256'], 'Execution binding evidence_helper_sha256 mismatch')
    return sha256(bp.read_bytes())


def certify(
    repo,
    summary,
    *,
    base=BASE,
    base_tree=BASE_TREE,
    patch_commit=PATCH_COMMIT,
    patch_tree=PATCH_TREE,
    expected_head=None,
    expected_tree=None,
    expected_main=None,
    expected_main_tree=None,
    authorized_paths=AUTHORIZED_POST_PATCH_PATHS,
    binding=None,
):
    repo = Path(repo).resolve(strict=True)
    require(Path(rev(repo, '--show-toplevel')).resolve() == repo, 'Pass repository root, not a subdirectory')
    require(rev(repo, base + '^{tree}') == base_tree, 'Pinned base commit/tree mismatch')
    require(rev(repo, patch_commit + '^{tree}') == patch_tree, 'Exact K19 patch commit/tree mismatch')
    require(is_ancestor(repo, base, patch_commit), 'Base commit is not an ancestor of patch commit')

    head_commit = rev(repo, 'HEAD')
    head_tree = rev(repo, 'HEAD^{tree}')
    if expected_head:
        require(head_commit == expected_head, f'HEAD ({head_commit}) != expected ({expected_head})')
    if expected_tree:
        require(head_tree == expected_tree, f'HEAD tree ({head_tree}) != expected ({expected_tree})')
    require(is_ancestor(repo, patch_commit, head_commit), 'Exact K19 patch commit is not an ancestor of HEAD')

    base_entries = tree_entries(repo, base_tree)
    patch_entries = tree_entries(repo, patch_tree)
    head_entries = tree_entries(repo, head_tree)
    check_objects(repo, head_entries)

    base_links = gitlinks(base_entries)
    patch_links = gitlinks(patch_entries)
    head_links = gitlinks(head_entries)
    require(base_links == patch_links == head_links, 'Gitlinks modified relative to pinned base/patch')

    parents = parent_commits(repo, head_commit)
    main_entries = None
    main_delta_paths = set()
    main_verified = None

    if len(parents) > 1:
        # FG03-A: A merge commit is ONLY accepted as main_merge_candidate if bound to a pinned main SHA + tree.
        m_sha = expected_main or PINNED_MAIN
        m_tree = expected_main_tree or PINNED_MAIN_TREE
        require(rev(repo, m_sha + '^{tree}') == m_tree, 'Pinned main commit/tree mismatch')
        require(is_ancestor(repo, base, m_sha), 'Pinned base is not an ancestor of pinned main')
        require(m_sha in parents, 'Merge commit does not have pinned main as a direct parent (arbitrary branch merge rejected)')
        other_parents = [p for p in parents if p != m_sha]
        require(
            any(is_ancestor(repo, patch_commit, p) for p in other_parents),
            'Merge commit WebUI parent does not descend from exact K19 patch commit',
        )
        main_entries = tree_entries(repo, m_tree)
        require(gitlinks(main_entries) == base_links, 'Pinned main gitlinks differ from pinned base')
        main_delta_paths = {
            p for p in set(base_entries) | set(main_entries) if base_entries.get(p) != main_entries.get(p)
        }
        # Every authentic main change (disjoint from authorized WebUI scope) must be preserved verbatim.
        for p in sorted(main_delta_paths):
            require(head_entries.get(p) == main_entries.get(p), 'Pinned main change not preserved verbatim: ' + p)
        main_verified = {'commit': m_sha, 'tree': m_tree, 'inherited_paths': sorted(main_delta_paths)}
        cert_mode = 'main_merge_candidate'
    else:
        if expected_main or expected_main_tree:
            require(False, 'expected_main specified on a non-merge commit')
        if is_ancestor(repo, PINNED_MAIN, head_commit):
            require(rev(repo, PINNED_MAIN + '^{tree}') == PINNED_MAIN_TREE, 'Pinned main commit/tree mismatch')
            require(is_ancestor(repo, base, PINNED_MAIN), 'Pinned base is not an ancestor of pinned main')
            main_entries = tree_entries(repo, PINNED_MAIN_TREE)
            require(gitlinks(main_entries) == base_links, 'Pinned main gitlinks differ from pinned base')
            main_delta_paths = {
                p for p in set(base_entries) | set(main_entries) if base_entries.get(p) != main_entries.get(p)
            }
            for p in sorted(main_delta_paths):
                require(head_entries.get(p) == main_entries.get(p), 'Pinned main change not preserved verbatim: ' + p)
            main_verified = {'commit': PINNED_MAIN, 'tree': PINNED_MAIN_TREE, 'inherited_paths': sorted(main_delta_paths)}
            cert_mode = 'post_convergence_candidate'
        else:
            cert_mode = 'historical_exact_patch' if (head_commit == patch_commit and head_tree == patch_tree) else 'corrected_candidate'

    # Full-tree worktree verification (verifies EVERY blob + gitlink in HEAD^{tree}, not only snapshot ROOTS)
    verify_worktree(repo, head_entries)
    inventory = snapshot(repo)['files']
    extra = sorted(set(inventory) - set(head_entries))
    require(not extra, 'Unexpected source inputs: ' + ', '.join(extra))

    # FG03-B: Strict scope policy separating authentic main-inherited changes vs authorized post-patch fixes
    delta_since_patch = sorted(
        p for p in set(patch_entries) | set(head_entries) if patch_entries.get(p) != head_entries.get(p)
    )
    inherited_from_main = []
    authorized_post_patch = []
    unauthorized = []
    for p in delta_since_patch:
        if main_entries is not None and p in main_delta_paths and head_entries.get(p) == main_entries.get(p):
            inherited_from_main.append(p)
        elif p in authorized_paths and not p.startswith(PROTECTED_INTEROP_PREFIXES):
            authorized_post_patch.append(p)
        else:
            unauthorized.append(p)
    require(not unauthorized, 'Out-of-scope or protected modification since 59b3b0c4: ' + ', '.join(unauthorized))

    summary_info = verify_post_integration_summary(repo, summary)
    r_hashes = runner_hashes(repo)
    binding_sha = None
    if binding is not None:
        binding_sha = verify_binding(
            binding,
            head_commit=head_commit,
            head_tree=head_tree,
            summary_sha256=summary_info['summary_sha256'],
            source_inventory_sha256=summary_info['source_inventory_sha256'],
            head_links=head_links,
            r_hashes=r_hashes,
        )

    return {
        'schema': 'michi.webui.post_integration_certification.v2',
        'certification_mode': cert_mode,
        'base': base,
        'base_tree': base_tree,
        'exact_patch_commit': patch_commit,
        'exact_patch_tree': patch_tree,
        'pinned_main': main_verified,
        'head_commit': head_commit,
        'head_tree': head_tree,
        'head_parents': parents,
        'head_blobs': sum(mode != '160000' for mode, _ in head_entries.values()),
        'gitlinks': head_links,
        'delta_since_patch_count': len(delta_since_patch),
        'authorized_post_patch_files': authorized_post_patch,
        'inherited_from_main_files': inherited_from_main,
        'worktree_checked': True,
        'full_tree_binding_verified': binding_sha is not None,
        'execution_binding_sha256': binding_sha,
        **r_hashes,
        **summary_info,
        'post_integration_certified': True,
        'scope': (
            'local 48-gate + Git provenance + scope-manifest certification bound to HEAD; '
            'not a cryptographic signature and external CI/ZimaOS remain separate'
        ),
    }


def write_execution_binding(repo, summary_path, binding_path):
    repo = Path(repo).resolve(strict=True)
    summary_path = Path(summary_path).resolve(strict=True)
    head_commit = rev(repo, 'HEAD')
    head_tree = rev(repo, 'HEAD^{tree}')
    head_entries = tree_entries(repo, head_tree)
    verify_worktree(repo, head_entries)
    info = verify_post_integration_summary(repo, summary_path)
    payload = {
        'schema': 'michi.webui.execution_binding.v1',
        'head_commit': head_commit,
        'head_tree': head_tree,
        'summary_sha256': info['summary_sha256'],
        'source_inventory_sha256': info['source_inventory_sha256'],
        'gitlinks': gitlinks(head_entries),
        **runner_hashes(repo),
    }
    Path(binding_path).write_text(json.dumps(payload, indent=2, sort_keys=True) + '\n', encoding='utf-8')
    return payload


def self_test():
    with tempfile.TemporaryDirectory(prefix='michi-wui-post-cert-test-') as tmp:
        root = Path(tmp)
        repo = root / 'repo'
        repo.mkdir()
        git(repo, 'init', '-q')
        git(repo, 'config', 'user.email', 'fixture@example.invalid')
        git(repo, 'config', 'user.name', 'Fixture')
        static = repo / 'crates/michi-api/static'
        static.mkdir(parents=True)
        (static / 'app.js').write_text('base\n')
        apps_dir = repo / 'apps/michi-server/src'
        apps_dir.mkdir(parents=True)
        (apps_dir / 'main.rs').write_text('fn main() {}\n')
        docs_dir = repo / 'docs/interop'
        docs_dir.mkdir(parents=True)
        (docs_dir / 'HANDOFF.md').write_text('v1\n')
        scripts_dir = repo / 'scripts'
        scripts_dir.mkdir(parents=True)
        (scripts_dir / 'run_webui_qh_checks.py').write_text('# runner\n')
        (scripts_dir / 'webui_qh_run_evidence.py').write_text('# helper\n')

        sub = repo / 'vendor/fixture'
        sub.mkdir(parents=True)
        git(sub, 'init', '-q')
        git(sub, 'config', 'user.email', 'fixture@example.invalid')
        git(sub, 'config', 'user.name', 'Fixture')
        (sub / 'source.txt').write_text('pinned\n')
        git(sub, 'add', '.')
        git(sub, 'commit', '-qm', 'pinned')
        pinned = rev(sub, 'HEAD')

        git(repo, 'add', 'crates', 'apps', 'docs', 'scripts')
        git(repo, 'update-index', '--add', '--cacheinfo', '160000,' + pinned + ',vendor/fixture')
        git(repo, 'commit', '-qm', 'base')
        base = rev(repo, 'HEAD')
        base_tree = rev(repo, 'HEAD^{tree}')

        # Simulated pinned main advancing with a legitimate docs/interop change
        git(repo, 'checkout', '-qb', 'main-sim', base)
        (docs_dir / 'HANDOFF.md').write_text('v2-main-canonical\n')
        git(repo, 'add', 'docs')
        git(repo, 'commit', '-qm', 'main docs update')
        main_commit = rev(repo, 'HEAD')
        main_tree = rev(repo, 'HEAD^{tree}')

        # Simulated unrelated rogue branch (not pinned main!)
        git(repo, 'checkout', '-qb', 'rogue-branch', base)
        (docs_dir / 'HANDOFF.md').write_text('rogue\n')
        git(repo, 'add', 'docs')
        git(repo, 'commit', '-qm', 'rogue change')
        rogue_commit = rev(repo, 'HEAD')

        # WebUI branch: exact K19 patch commit -> corrected candidate commit
        git(repo, 'checkout', '-qb', 'webui', base)
        (static / 'app.js').write_text('k19_patch\n')
        git(repo, 'add', '.')
        git(repo, 'commit', '-qm', 'k19 patch')
        patch_commit = rev(repo, 'HEAD')
        patch_tree = rev(repo, 'HEAD^{tree}')
        snap_patch = snapshot(repo)

        (static / 'app.js').write_text('k19_corrected\n')
        git(repo, 'add', '.')
        git(repo, 'commit', '-qm', 'post-integration fix')
        head = rev(repo, 'HEAD')
        head_tree = rev(repo, 'HEAD^{tree}')

        logs = root / 'logs'
        logs.mkdir()
        gates = list(build_tasks())

        def build_summary(target_logs):
            target_logs.mkdir(exist_ok=True)
            results = []
            for name in gates:
                log = target_logs / (name + '.log')
                log.write_bytes(b'fixture only\n')
                results.append({'gate': name, 'status': 'PASS', 'exit_code': 0, 'log_sha256': sha256(log.read_bytes())})
            snap = snapshot(repo)
            rep = {
                'scope': 'full_local',
                'gate_inventory': gates,
                'total': len(gates),
                'passed': len(gates),
                'results': results,
                'snapshot_before': snap,
                'snapshot_after': snap,
            }
            sp = target_logs / 'summary.json'
            sp.write_text(json.dumps(rep))
            return sp, rep, results

        summary, report, results = build_summary(logs)
        binding_path = logs / 'execution_binding.json'
        write_execution_binding(repo, summary, binding_path)

        auth_set = frozenset({'crates/michi-api/static/app.js'})
        checks = []

        def run(**ov):
            kw = dict(
                base=base,
                base_tree=base_tree,
                patch_commit=patch_commit,
                patch_tree=patch_tree,
                expected_head=head,
                expected_tree=head_tree,
                authorized_paths=auth_set,
                binding=binding_path,
            )
            kw.update(ov)
            return certify(repo, kw.pop('summary', summary), **kw)

        def expect(name, fn):
            fn()
            checks.append(name)

        def rejects(name, fn, match):
            try:
                fn()
            except ValueError as exc:
                require(match in str(exc), f'{name}: wrong rejection: {exc}')
                checks.append(name)
            else:
                raise AssertionError(f'{name}: unexpectedly accepted')

        # Positive 1: Corrected candidate + full-tree execution binding
        def good():
            res = run()
            require(res['post_integration_certified'] is True and res['gates'] == 48, 'Wrong certified fields')
            require(res['certification_mode'] == 'corrected_candidate', 'Wrong mode')
            require(res['full_tree_binding_verified'] is True, 'Binding not verified')
            require(res['authorized_post_patch_files'] == ['crates/michi-api/static/app.js'], 'Wrong authorized list')

        expect('valid corrected candidate with full-tree binding accepted', good)

        # Negative 1..15 (existing core integrity controls)
        rejects('wrong expected HEAD rejected', lambda: run(expected_head=patch_commit), 'HEAD (')
        rejects('wrong expected tree rejected', lambda: run(expected_tree=patch_tree), 'HEAD tree (')

        (static / 'app.js').write_text('dirty\n')
        try:
            rejects('dirty worktree rejected', run, 'Worktree blob mismatch')
        finally:
            (static / 'app.js').write_text('k19_corrected\n')

        extra_f = static / 'extra.js'
        extra_f.write_text('untracked\n')
        try:
            rejects('untracked source input rejected', run, 'Unexpected source inputs')
        finally:
            extra_f.unlink()

        (logs / (gates[0] + '.log')).write_bytes(b'tampered\n')
        rejects('tampered gate log rejected', run, 'Log changed')
        (logs / (gates[0] + '.log')).write_bytes(b'fixture only\n')

        (logs / (gates[0] + '.log')).unlink()
        try:
            rejects('missing gate log rejected', run, 'Log missing')
        finally:
            (logs / (gates[0] + '.log')).write_bytes(b'fixture only\n')

        inc_summary = logs / 'incomplete.json'
        inc_rep = dict(report)
        inc_rep.pop('snapshot_after')
        inc_summary.write_text(json.dumps(inc_rep))
        rejects('incomplete summary rejected', lambda: run(summary=inc_summary, binding=None), 'Incomplete summary')

        omit_summary = logs / 'omitted.json'
        omit_summary.write_text(json.dumps(dict(report, results=results[:-1], total=len(gates) - 1, passed=len(gates) - 1)))
        rejects('omitted gate rejected', lambda: run(summary=omit_summary, binding=None), 'Incomplete or selected gate inventory')

        fail_results = [dict(r) for r in results]
        fail_results[0]['status'] = 'FAIL'
        fail_results[0]['exit_code'] = 1
        fail_summary = logs / 'failed.json'
        fail_summary.write_text(json.dumps(dict(report, results=fail_results, passed=len(gates) - 1)))
        rejects('failed gate rejected', lambda: run(summary=fail_summary, binding=None), 'Gate count mismatch')

        fail_lie = logs / 'failed_lie.json'
        fail_lie.write_text(json.dumps(dict(report, results=fail_results, passed=len(gates))))
        rejects('falsified passed count with FAIL gate rejected', lambda: run(summary=fail_lie, binding=None), 'Gate not passed')

        dup_results = list(results[:-1]) + [dict(results[0])]
        dup_summary = logs / 'duplicate.json'
        dup_summary.write_text(json.dumps(dict(report, results=dup_results)))
        rejects('duplicate gate rejected', lambda: run(summary=dup_summary, binding=None), 'Duplicate gate')

        other_commit_summary = logs / 'other_commit.json'
        other_commit_summary.write_text(json.dumps(dict(report, snapshot_before=snap_patch, snapshot_after=snap_patch)))
        rejects('evidence from another commit rejected', lambda: run(summary=other_commit_summary, binding=None), 'Source inventory changed')

        sel_summary = logs / 'selected.json'
        sel_summary.write_text(json.dumps(dict(report, scope='selected')))
        rejects('selected scope summary rejected', lambda: run(summary=sel_summary, binding=None), 'Incomplete or selected gate inventory')

        alias = logs / 'alias.json'
        alias.symlink_to(summary)
        rejects('symlink summary rejected', lambda: run(summary=alias, binding=None), 'Summary must be a regular file')

        (sub / 'source.txt').write_text('mutated\n')
        try:
            rejects('dirty submodule rejected', run, 'Submodule dirty')
        finally:
            git(sub, 'restore', 'source.txt')

        git(sub, 'commit', '--allow-empty', '-qm', 'drift')
        drifted = rev(sub, 'HEAD')
        try:
            rejects('wrong submodule HEAD rejected', run, 'Submodule HEAD mismatch')
            git(repo, 'checkout', '-qb', 'bad-gitlink', head)
            git(repo, 'update-index', '--cacheinfo', '160000,' + drifted + ',vendor/fixture')
            git(repo, 'commit', '-qm', 'bump gitlink')
            bad_h, bad_t = rev(repo, 'HEAD'), rev(repo, 'HEAD^{tree}')
            rejects('modified gitlink in HEAD rejected', lambda: run(expected_head=bad_h, expected_tree=bad_t, binding=None), 'Gitlinks modified')
        finally:
            git(repo, 'checkout', '-q', head)
            git(sub, 'checkout', '--detach', pinned)

        rejects('forged historical patch tree rejected', lambda: run(patch_tree=base_tree), 'Exact K19 patch commit/tree mismatch')

        # FG03-B Negative: out-of-scope modification (e.g. modifying protected interop / unauthorized path)
        git(repo, 'checkout', '-qb', 'oos-branch', head)
        (repo / 'crates/michi-api/src').mkdir(parents=True, exist_ok=True)
        (repo / 'crates/michi-api/src/aircat_hack.rs').write_text('// unauthorized\n')
        git(repo, 'add', '.')
        git(repo, 'commit', '-qm', 'unauthorized interop edit')
        oos_h, oos_t = rev(repo, 'HEAD'), rev(repo, 'HEAD^{tree}')
        oos_logs = root / 'logs_oos'
        oos_sum, _, _ = build_summary(oos_logs)
        try:
            rejects('out-of-scope/protected modification rejected', lambda: run(summary=oos_sum, expected_head=oos_h, expected_tree=oos_t, binding=None), 'Out-of-scope or protected modification')
        finally:
            git(repo, 'checkout', '-q', head)

        # FG03-C Negative: partial snapshot replay (apps/ changed -> same snapshot(repo), different full HEAD^{tree})
        git(repo, 'checkout', '-qb', 'apps-only-change', head)
        (apps_dir / 'main.rs').write_text('fn main() { /* altered outside ROOTS */ }\n')
        git(repo, 'add', 'apps')
        git(repo, 'commit', '-qm', 'apps change outside snapshot ROOTS')
        apps_h, apps_t = rev(repo, 'HEAD'), rev(repo, 'HEAD^{tree}')
        try:
            # Even if apps/ were allowed in scope, replaying head's binding MUST fail full-tree/commit check!
            rejects(
                'partial snapshot replay from another revision rejected by binding',
                lambda: run(
                    expected_head=apps_h,
                    expected_tree=apps_t,
                    authorized_paths=auth_set | {'apps/michi-server/src/main.rs'},
                    binding=binding_path,
                ),
                'Execution binding commit mismatch',
            )
            # And without allowing apps/, scope check rejects it too!
            rejects(
                'unauthorized change outside snapshot ROOTS rejected by scope policy',
                lambda: run(expected_head=apps_h, expected_tree=apps_t, binding=None),
                'Out-of-scope or protected modification',
            )
        finally:
            git(repo, 'checkout', '-q', head)

        # FG03-A Positive + Negatives: valid merge with pinned main vs arbitrary rogue branch merge vs wrong main tree
        git(repo, 'checkout', '-qb', 'valid-merge', main_commit)
        git(repo, 'merge', '--no-ff', head, '-m', 'merge webui into pinned main')
        vm_h, vm_t = rev(repo, 'HEAD'), rev(repo, 'HEAD^{tree}')
        vm_logs = root / 'logs_vm'
        vm_sum, _, _ = build_summary(vm_logs)
        vm_bind = vm_logs / 'binding.json'
        write_execution_binding(repo, vm_sum, vm_bind)
        try:
            def valid_merge_ok():
                res = run(
                    summary=vm_sum,
                    expected_head=vm_h,
                    expected_tree=vm_t,
                    expected_main=main_commit,
                    expected_main_tree=main_tree,
                    binding=vm_bind,
                )
                require(res['certification_mode'] == 'main_merge_candidate', 'Wrong merge mode')
                require(res['inherited_from_main_files'] == ['docs/interop/HANDOFF.md'], 'Main-inherited file not classified')
                require(res['authorized_post_patch_files'] == ['crates/michi-api/static/app.js'], 'WebUI file not classified')
                require(res['pinned_main']['commit'] == main_commit, 'Pinned main missing')

            expect('valid merge with pinned main & inherited main changes accepted', valid_merge_ok)
            rejects(
                'wrong pinned main tree rejected on merge',
                lambda: run(summary=vm_sum, expected_head=vm_h, expected_tree=vm_t, expected_main=main_commit, expected_main_tree=base_tree, binding=vm_bind),
                'Pinned main commit/tree mismatch',
            )
            rejects(
                'wrong pinned main SHA rejected on merge',
                lambda: run(summary=vm_sum, expected_head=vm_h, expected_tree=vm_t, expected_main=rogue_commit, expected_main_tree=rev(repo, rogue_commit + '^{tree}'), binding=vm_bind),
                'direct parent',
            )
        finally:
            git(repo, 'checkout', '-q', head)

        # Merge with arbitrary rogue branch masquerading as main_merge_candidate -> REJECTED!
        git(repo, 'checkout', '-qb', 'rogue-merge', rogue_commit)
        git(repo, 'merge', '--no-ff', head, '-m', 'merge with rogue branch')
        rm_h, rm_t = rev(repo, 'HEAD'), rev(repo, 'HEAD^{tree}')
        rm_logs = root / 'logs_rm'
        rm_sum, _, _ = build_summary(rm_logs)
        try:
            rejects(
                'merge with arbitrary non-main branch rejected',
                lambda: run(summary=rm_sum, expected_head=rm_h, expected_tree=rm_t, expected_main=main_commit, expected_main_tree=main_tree, binding=None),
                'direct parent',
            )
        finally:
            git(repo, 'checkout', '-q', head)

        # Non-ancestor branch rejected
        git(repo, 'checkout', '-qb', 'unrelated', base)
        (static / 'app.js').write_text('other\n')
        git(repo, 'add', '.')
        git(repo, 'commit', '-qm', 'diverged')
        oh, ot = rev(repo, 'HEAD'), rev(repo, 'HEAD^{tree}')
        try:
            rejects('non-ancestor of exact patch commit rejected', lambda: run(expected_head=oh, expected_tree=ot, binding=None), 'not an ancestor')
        finally:
            git(repo, 'checkout', '-q', head)

    print(f'{len(checks)}/{len(checks)} post-integration certification controls PASS: ' + '; '.join(checks))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--repo', type=Path, default=Path.cwd())
    p.add_argument('--summary', type=Path, help='Full 48-gate summary.json produced on HEAD')
    p.add_argument('--binding', type=Path, help='Execution binding JSON tying summary to full HEAD commit/tree')
    p.add_argument('--write-binding', type=Path, help='Generate execution binding JSON for --summary on current HEAD')
    p.add_argument('--expected-head', help='Optional full 40-hex commit SHA expected at HEAD')
    p.add_argument('--expected-tree', help='Optional full 40-hex tree SHA expected at HEAD^{tree}')
    p.add_argument('--expected-main', help='Pinned 40-hex main SHA for main_merge_candidate certification')
    p.add_argument('--expected-main-tree', help='Pinned 40-hex main tree SHA for main_merge_candidate certification')
    p.add_argument('--self-test', action='store_true')
    args = p.parse_args()
    if args.self_test:
        self_test()
        return 0
    if not args.summary:
        p.error('supply --summary <path/to/summary.json> or --self-test')
    for flag, val in (
        ('--expected-head', args.expected_head),
        ('--expected-tree', args.expected_tree),
        ('--expected-main', args.expected_main),
        ('--expected-main-tree', args.expected_main_tree),
    ):
        if val and not re.fullmatch(r'[0-9a-f]{40}', val):
            p.error(f'{flag} must be a 40-hex SHA')
    try:
        if args.write_binding:
            payload = write_execution_binding(args.repo, args.summary, args.write_binding)
            print(json.dumps(payload, indent=2))
            return 0
        result = certify(
            args.repo,
            args.summary,
            expected_head=args.expected_head,
            expected_tree=args.expected_tree,
            expected_main=args.expected_main,
            expected_main_tree=args.expected_main_tree,
            binding=args.binding,
        )
        print(json.dumps(result, indent=2))
        return 0
    except (ValueError, OSError, UnicodeError, KeyError) as exc:
        print(json.dumps({'post_integration_certified': False, 'error': str(exc)}, indent=2))
        return 1


if __name__ == '__main__':
    raise SystemExit(main())
