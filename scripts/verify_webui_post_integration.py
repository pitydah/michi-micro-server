#!/usr/bin/env python3
"""WUI-HANDOFF-02 Post-Integration Certification Verifier.

Read-only Git + 48-gate regression evidence verifier for corrected integration
commits descended from the exact certified K19 patch commit (59b3b0c4).
Never alters verify_webui_qh_promotion.py hashes or weakens the 48-gate contract.
"""
import argparse
import hashlib
import json
import os
import re
import subprocess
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


def is_ancestor(repo, ancestor, descendant):
    p = subprocess.run(
        ['git', '-C', str(repo), 'merge-base', '--is-ancestor', ancestor, descendant],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        env=git_env(),
        check=False,
    )
    return p.returncode == 0


def gitlinks(entries):
    return {path: oid for path, (mode, oid) in entries.items() if mode == '160000'}


def verify_post_integration_summary(repo, summary):
    summary = Path(summary)
    require(not summary.is_symlink() and summary.is_file(), 'Summary must be a regular file')
    summary = summary.resolve(strict=True)
    raw = summary.read_bytes()
    report = json.loads(raw.decode('utf-8'))
    expected = list(build_tasks())
    require(len(expected) == 48, f'Unexpected gate inventory size ({len(expected)} != 48)')

    results = report.get('results', [])
    names = [r.get('gate') for r in results]
    require(
        report.get('scope') == 'full_local'
        and names == expected
        and report.get('gate_inventory') == expected,
        'Incomplete or selected gate inventory',
    )
    require(
        len(set(names)) == len(expected)
        and report.get('total') == len(expected)
        and report.get('passed') == len(expected),
        'Gate count mismatch',
    )
    logs_dir = summary.parent
    for r in results:
        name = r.get('gate')
        require(r.get('status') == 'PASS' and r.get('exit_code') == 0, 'Gate not passed: ' + str(name))
        log_path = logs_dir / (name + '.log')
        require(
            not log_path.is_symlink()
            and log_path.is_file()
            and digest(log_path.read_bytes()) == r.get('log_sha256'),
            'Log missing or changed: ' + str(name),
        )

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


def certify(
    repo,
    summary,
    *,
    base=BASE,
    base_tree=BASE_TREE,
    patch_commit=PATCH_COMMIT,
    patch_tree=PATCH_TREE,
    expected_head=None,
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
    require(is_ancestor(repo, patch_commit, head_commit), 'Exact K19 patch commit is not an ancestor of HEAD')

    base_entries = tree_entries(repo, base_tree)
    patch_entries = tree_entries(repo, patch_tree)
    head_entries = tree_entries(repo, head_tree)
    check_objects(repo, head_entries)

    base_links = gitlinks(base_entries)
    patch_links = gitlinks(patch_entries)
    head_links = gitlinks(head_entries)
    require(base_links == patch_links == head_links, 'Gitlinks modified relative to pinned base/patch')

    verify_worktree(repo, head_entries)
    inventory = snapshot(repo)['files']
    extra = sorted(set(inventory) - set(head_entries))
    require(not extra, 'Unexpected source inputs: ' + ', '.join(extra))

    delta_since_patch = sorted(
        p for p in set(patch_entries) | set(head_entries) if patch_entries.get(p) != head_entries.get(p)
    )
    summary_info = verify_post_integration_summary(repo, summary)
    return {
        'schema': 'michi.webui.post_integration_certification.v1',
        'base': base,
        'base_tree': base_tree,
        'exact_patch_commit': patch_commit,
        'exact_patch_tree': patch_tree,
        'head_commit': head_commit,
        'head_tree': head_tree,
        'head_blobs': sum(mode != '160000' for mode, _ in head_entries.values()),
        'gitlinks': head_links,
        'delta_since_patch_count': len(delta_since_patch),
        'delta_since_patch_files': delta_since_patch,
        'worktree_checked': True,
        **summary_info,
        'post_integration_certified': True,
        'scope': 'local 48-gate + Git provenance certification bound to corrected HEAD; external CI/ZimaOS remain separate',
    }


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

        sub = repo / 'vendor/fixture'
        sub.mkdir(parents=True)
        git(sub, 'init', '-q')
        git(sub, 'config', 'user.email', 'fixture@example.invalid')
        git(sub, 'config', 'user.name', 'Fixture')
        (sub / 'source.txt').write_text('pinned\n')
        git(sub, 'add', '.')
        git(sub, 'commit', '-qm', 'pinned')
        pinned = rev(sub, 'HEAD')

        git(repo, 'add', 'crates')
        git(repo, 'update-index', '--add', '--cacheinfo', '160000,' + pinned + ',vendor/fixture')
        git(repo, 'commit', '-qm', 'base')
        base = rev(repo, 'HEAD')
        base_tree = rev(repo, 'HEAD^{tree}')

        (static / 'app.js').write_text('k19_patch\n')
        git(repo, 'add', '.')
        git(repo, 'commit', '-qm', 'k19 patch')
        patch_commit = rev(repo, 'HEAD')
        patch_tree = rev(repo, 'HEAD^{tree}')

        (static / 'app.js').write_text('k19_corrected\n')
        git(repo, 'add', '.')
        git(repo, 'commit', '-qm', 'post-integration fix')
        head = rev(repo, 'HEAD')

        logs = root / 'logs'
        logs.mkdir()
        gates = list(build_tasks())
        results = []
        for name in gates:
            log = logs / (name + '.log')
            log.write_bytes(b'fixture only\n')
            results.append({'gate': name, 'status': 'PASS', 'exit_code': 0, 'log_sha256': sha256(log.read_bytes())})
        snap = snapshot(repo)
        report = {
            'scope': 'full_local',
            'gate_inventory': gates,
            'total': len(gates),
            'passed': len(gates),
            'results': results,
            'snapshot_before': snap,
            'snapshot_after': snap,
        }
        summary = logs / 'summary.json'
        summary.write_text(json.dumps(report))

        checks = []

        def run(**ov):
            kw = dict(base=base, base_tree=base_tree, patch_commit=patch_commit, patch_tree=patch_tree, expected_head=head)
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

        def good():
            res = run()
            require(res['post_integration_certified'] is True and res['gates'] == 48, 'Wrong certified fields')
            require(res['delta_since_patch_files'] == ['crates/michi-api/static/app.js'], 'Wrong delta list')

        expect('valid descendant commit and complete 48-gate summary accepted', good)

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

        rejects('wrong expected HEAD rejected', lambda: run(expected_head=patch_commit), 'HEAD (')

        (sub / 'source.txt').write_text('mutated\n')
        try:
            rejects('dirty submodule rejected', run, 'Submodule dirty')
        finally:
            git(sub, 'restore', 'source.txt')

        alias = logs / 'alias.json'
        alias.symlink_to(summary)
        rejects('symlink summary rejected', lambda: run(summary=alias), 'Summary must be a regular file')

        (logs / (gates[0] + '.log')).write_bytes(b'tampered\n')
        rejects('tampered gate log rejected', run, 'Log missing or changed')
        (logs / (gates[0] + '.log')).write_bytes(b'fixture only\n')

        bad_rep = dict(report, scope='selected')
        bad_summary = logs / 'selected.json'
        bad_summary.write_text(json.dumps(bad_rep))
        rejects('selected scope summary rejected', lambda: run(summary=bad_summary), 'Incomplete or selected gate inventory')

        stale_rep = dict(report, snapshot_before={'sha256': '0' * 64, 'files': {}, 'absent_roots': []})
        stale_summary = logs / 'stale.json'
        stale_summary.write_text(json.dumps(stale_rep))
        rejects('snapshot drift rejected', lambda: run(summary=stale_summary), 'Source inventory changed')

        # Non-ancestor branch rejected
        git(repo, 'checkout', '-qb', 'unrelated', base)
        (static / 'app.js').write_text('other\n')
        git(repo, 'add', '.')
        git(repo, 'commit', '-qm', 'diverged')
        other_head = rev(repo, 'HEAD')
        try:
            rejects('non-ancestor of exact patch commit rejected', lambda: run(expected_head=other_head), 'not an ancestor')
        finally:
            git(repo, 'checkout', '-q', head)

    print(f'{len(checks)}/{len(checks)} post-integration certification controls PASS: ' + '; '.join(checks))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--repo', type=Path, default=Path.cwd())
    p.add_argument('--summary', type=Path, help='Full 48-gate summary.json produced on HEAD')
    p.add_argument('--expected-head', help='Optional full 40-hex commit SHA expected at HEAD')
    p.add_argument('--self-test', action='store_true')
    args = p.parse_args()
    if args.self_test:
        self_test()
        return 0
    if not args.summary:
        p.error('supply --summary <path/to/summary.json> or --self-test')
    if args.expected_head and not re.fullmatch(r'[0-9a-f]{40}', args.expected_head):
        p.error('--expected-head must be a 40-hex SHA')
    try:
        result = certify(args.repo, args.summary, expected_head=args.expected_head)
        print(json.dumps(result, indent=2))
        return 0
    except (ValueError, OSError, UnicodeError, KeyError) as exc:
        print(json.dumps({'post_integration_certified': False, 'error': str(exc)}, indent=2))
        return 1


if __name__ == '__main__':
    raise SystemExit(main())
