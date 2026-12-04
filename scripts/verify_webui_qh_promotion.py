#!/usr/bin/env python3
"""K19 comparison/checkout gate. Read-only Git verification; never promotes or deploys.
Run from an independently checked copy of this script with Python 3.10+ and Git.
A structural comparison is not UX, security, or production certification.
"""
import argparse
import hashlib
import json
import os
import re
import stat
import subprocess
import tempfile
from pathlib import Path

BASE = 'a9df2bf6b5e8119feb89dd38dd24e89d155cf4e6'
BASE_TREE = '8c66ea884fa2be9d493b6764c60e51804f6d6224'
BASELINE_SHA = '6b4b239c64211d2d16a8b7d29443c7b56e9d33c008447c10dcc58a2944da9425'
BASELINE_TREE = 'f589b8c430994bd7b8cb88e185b71d83b81057a6'
BASELINE_PATHS = 131
ZERO = '0' * 40
ALLOWED = re.compile(r'(?:crates/michi-api/static/app\.js|crates/michi-api/webui-js/\d{2}-[a-z-]+\.js|scripts/(?:test_webui_qh_[a-z0-9_]+\.(?:py|mjs)|audit_webui_qh_[a-z0-9_]+\.cjs|webui_qh_[a-z0-9_]+\.(?:json|py)|build_webui_qh_js\.py|benchmark_webui_qh_library\.py|run_webui_qh_checks\.py|verify_webui_qh_promotion\.py))\Z')


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha256(raw):
    return hashlib.sha256(raw).hexdigest()


def git_blob(raw):
    return hashlib.sha1(b'blob ' + str(len(raw)).encode() + b'\0' + raw).hexdigest()


def git_env():
    # Refuse inherited index/object/config/repository overrides. Git remains a trusted executable.
    env = {k: v for k, v in os.environ.items() if not k.startswith('GIT_')}
    env.update(GIT_OPTIONAL_LOCKS='0', GIT_NO_REPLACE_OBJECTS='1', GIT_NO_LAZY_FETCH='1', GIT_CONFIG_NOSYSTEM='1', GIT_CONFIG_GLOBAL=os.devnull, LC_ALL='C')
    return env


def git(repo, *args, env=None, data=None):
    p = subprocess.run(['git', '-C', str(repo), *args], input=data, stdout=subprocess.PIPE,
                       stderr=subprocess.PIPE, env=git_env() if env is None else env, check=False)
    if p.returncode:
        raise ValueError('Git ' + ' '.join(args[:3]) + ' failed: ' + p.stderr.decode('utf-8', 'replace').strip())
    return p.stdout


def rev(repo, spec, env=None):
    return git(repo, 'rev-parse', spec, env=env).decode().strip()


def tree_entries(repo, tree, env=None):
    entries = {}
    for record in git(repo, 'ls-tree', '-r', '-z', tree, env=env).split(b'\0'):
        if not record:
            continue
        header, name = record.split(b'\t', 1)
        mode, kind, oid = header.decode('ascii').split()
        require((kind == 'blob' and mode in ('100644', '100755', '120000')) or
                (kind == 'commit' and mode == '160000'), 'Unsupported base tree entry: ' + repr(name))
        path = name.decode('utf-8', 'strict')
        require(path not in entries, 'Duplicate tree path: ' + path)
        entries[path] = (mode, oid)
    return entries


def check_objects(repo, entries, env=None):
    # A gitlink is a pinned commit in a different repository. Its object need not
    # exist in the superproject store; its exact mode/OID are checked in both trees.
    oids = sorted({oid for mode, oid in entries.values() if mode != '160000'})
    if not oids:
        return
    rows = git(repo, 'cat-file', '--batch-check=%(objectname) %(objecttype)',
               env=env, data=('\n'.join(oids) + '\n').encode()).decode().splitlines()
    require(rows == [oid + ' blob' for oid in oids], 'Missing or non-blob Git objects in tree')


def patch_entries(raw):
    sections = re.split(rb'(?m)(?=^diff --git )', raw)
    require(sections[0] == b'' and len(sections) > 1, 'Expected full-index cumulative patch')
    entries = {}
    for section in sections[1:]:
        rows = section.split(b'\n')
        head = re.fullmatch(rb'diff --git a/([A-Za-z0-9_./-]+) b/([A-Za-z0-9_./-]+)', rows[0])
        require(head is not None and head[1] == head[2], 'Unsupported diff header')
        name = head[1].decode('ascii')
        require(all(p not in ('', '.', '..', '.git') for p in name.split('/')), 'Unsafe patch path: ' + name)
        require(name not in entries, 'Duplicate patch path: ' + name)
        new = re.fullmatch(rb'new file mode (100644|100755)', rows[1])
        deleted = re.fullmatch(rb'deleted file mode (100644|100755)', rows[1])
        idx = re.fullmatch(rb'index ([0-9a-f]{40})\.\.([0-9a-f]{40})(?: (100644|100755))?', rows[2 if new or deleted else 1])
        require(idx is not None, 'Unsealed or unsupported index: ' + name)
        before, after = idx[1].decode(), idx[2].decode()
        if new:
            require(before == ZERO and after != ZERO and idx[3] is None, 'Invalid new-file metadata: ' + name)
            mode = new[1].decode()
        elif deleted:
            require(after == ZERO and before != ZERO and idx[3] is None, 'Invalid deleted-file metadata: ' + name)
            mode = deleted[1].decode()
        else:
            require(before != ZERO and after != ZERO and idx[3] is not None, 'Invalid changed-file metadata: ' + name)
            mode = idx[3].decode()
        entries[name] = (before, after, mode)
    return entries


def apply_tree(repo, raw, base, base_tree, base_entries, env):
    entries = patch_entries(raw)
    expected = dict(base_entries)
    for path, (before, after, mode) in entries.items():
        require((path not in base_entries if before == ZERO else base_entries.get(path) == (mode, before)), 'Preimage/mode mismatch: ' + path)
        if after == ZERO:
            expected.pop(path)
        else:
            expected[path] = (mode, after)
    git(repo, 'read-tree', base, env=env)
    git(repo, 'apply', '--cached', '--whitespace=error', '--check', '-', env=env, data=raw)
    git(repo, 'apply', '--cached', '--whitespace=error', '-', env=env, data=raw)
    tree = git(repo, 'write-tree', env=env).decode().strip()
    require(tree != base_tree, 'No effective changes from base')
    actual = tree_entries(repo, tree, env)
    require(actual == expected, 'Applied tree differs from full-index postimages/modes')
    check_objects(repo, actual, env)
    git(repo, 'apply', '--cached', '--whitespace=error', '--reverse', '--check', '-', env=env, data=raw)
    git(repo, 'apply', '--cached', '--whitespace=error', '--reverse', '-', env=env, data=raw)
    require(git(repo, 'write-tree', env=env).decode().strip() == base_tree, 'Reverse did not restore pinned tree')
    return tree, actual, entries


def verify_worktree(repo, expected):
    """Check regular blobs by bytes and gitlinks by initialized, clean pinned checkout."""
    for path, (mode, oid) in expected.items():
        p = repo
        for component in path.split('/')[:-1]:
            p = p / component
            require(not p.is_symlink() and p.is_dir(), 'Unsafe/missing parent: ' + path)
        p = repo / path
        if mode == '160000':
            require(not p.is_symlink() and p.is_dir(), 'Missing or unsafe submodule: ' + path)
            require(Path(rev(p, '--show-toplevel')).resolve() == p.resolve(),
                    'Submodule not initialized: ' + path)
            require(rev(p, 'HEAD') == oid, 'Submodule HEAD mismatch: ' + path)
            require(not git(p, 'status', '--porcelain', '--untracked-files=all', '--ignore-submodules=none'),
                    'Submodule dirty: ' + path)
            continue
        if mode == '120000':
            require(p.is_symlink(), 'Missing Git symlink: ' + path)
            raw = os.fsencode(os.readlink(p))
        else:
            require(not p.is_symlink() and p.is_file(), 'Missing/non-regular worktree path: ' + path)
            require(bool(p.stat().st_mode & stat.S_IXUSR) == (mode == '100755'), 'Worktree mode mismatch: ' + path)
            raw = p.read_bytes()
        require(git_blob(raw) == oid, 'Worktree blob mismatch: ' + path)


def compare(repo, baseline, candidate, candidate_sha, *, base=BASE, base_tree=BASE_TREE,
            baseline_sha=BASELINE_SHA, baseline_tree=BASELINE_TREE, baseline_paths=BASELINE_PATHS,
            check_worktree=False, allowed=ALLOWED):
    repo = Path(repo).resolve(strict=True)
    require(Path(rev(repo, '--show-toplevel')).resolve() == repo, 'Pass repository root, not a subdirectory')
    require(rev(repo, 'HEAD') == base and rev(repo, base + '^{tree}') == base_tree, 'Wrong pinned HEAD/tree')
    base_entries = tree_entries(repo, base_tree)
    check_objects(repo, base_entries)
    baseline_raw, candidate_raw = Path(baseline).read_bytes(), Path(candidate).read_bytes()
    require(sha256(baseline_raw) == baseline_sha, 'Frozen v0.32.6 SHA-256 mismatch')
    require(sha256(candidate_raw) == candidate_sha, 'Candidate SHA-256 mismatch')
    require(baseline_raw != candidate_raw, 'Candidate is identical to frozen baseline')
    objects = Path(git(repo, 'rev-parse', '--git-path', 'objects').decode().strip())
    if not objects.is_absolute():
        objects = (repo / objects).resolve()
    with tempfile.TemporaryDirectory(prefix='michi-qh-promotion-') as tmp:
        tmp = Path(tmp)
        (tmp / 'objects').mkdir()
        env = dict(git_env(), GIT_INDEX_FILE=str(tmp / 'index'), GIT_OBJECT_DIRECTORY=str(tmp / 'objects'),
                   GIT_ALTERNATE_OBJECT_DIRECTORIES=str(objects))
        bt, be, bp = apply_tree(repo, baseline_raw, base, base_tree, base_entries, env)
        require(bt == baseline_tree and len(bp) == baseline_paths, 'Frozen v0.32.6 tree/path count mismatch')
        ct, ce, cp = apply_tree(repo, candidate_raw, base, base_tree, base_entries, env)
        require(set(bp) <= set(cp), 'Candidate lost cumulative baseline patch paths')
        changes = sorted(p for p in set(be) | set(ce) if be.get(p) != ce.get(p))
        require(bool(changes), 'No tree difference from frozen baseline')
        rejected = [p for p in changes if p not in ce or not allowed.fullmatch(p)]
        require(not rejected, 'Out-of-scope change vs v0.32.6: ' + ', '.join(rejected))
        if check_worktree:
            verify_worktree(repo, ce)
            # Detect unexpected untracked source inputs even if ignored by Git.
            from webui_qh_run_evidence import snapshot
            inventory = snapshot(repo)['files']
            extra = sorted(set(inventory) - set(ce))
            require(not extra, 'Unexpected source inputs: ' + ', '.join(extra))
    return {'base': base, 'base_tree': base_tree, 'base_blobs': sum(mode != '160000' for mode, _ in base_entries.values()),
            'base_gitlinks': {path: oid for path, (mode, oid) in base_entries.items() if mode == '160000'},
            'baseline_sha256': baseline_sha, 'baseline_tree': bt, 'baseline_paths': len(bp),
            'candidate_sha256': candidate_sha, 'candidate_tree': ct, 'candidate_paths': len(cp),
            'changed_since_baseline': changes, 'worktree_checked': check_worktree,
            'scope': 'local structural comparison only; independent UX review and external integration remain separate'}


def verify_summary(repo, patch, summary):
    from webui_qh_run_evidence import evaluate, patch_postimages, snapshot
    from run_webui_qh_checks import build_tasks
    summary = Path(summary)
    require(not summary.is_symlink() and summary.is_file(), 'Summary must be a regular file')
    summary = summary.resolve(strict=True)
    raw = summary.read_bytes()
    report = json.loads(raw.decode('utf-8'))
    expected = build_tasks()
    require(len(expected) == 48, 'Unexpected gate inventory size; review explicitly')
    verdict = evaluate(report, expected, summary.parent, patch_postimages(repo, Path(patch).read_bytes()), snapshot(repo))
    require(verdict['eligible'], 'Regression evidence not eligible: ' + '; '.join(verdict['issues']))
    return {'gates': len(expected), 'summary_sha256': sha256(raw), 'regression_evidence_eligible': True}


def self_test():
    with tempfile.TemporaryDirectory(prefix='michi-qh-promotion-test-') as tmp:
        root = Path(tmp); repo = root / 'repo'; repo.mkdir()
        git(repo, 'init', '-q'); git(repo, 'config', 'user.email', 'fixture@example.invalid'); git(repo, 'config', 'user.name', 'Fixture')
        static = repo / 'crates/michi-api/static'; static.mkdir(parents=True)
        script = repo / 'scripts'; script.mkdir()
        (static / 'app.js').write_text('base\n'); (static / 'index.html').write_text('unchanged\n')
        # A real nested Git repository provides a gitlink whose commit is absent
        # from the parent store (the normal case for submodules). No network.
        sub = repo / 'vendor/fixture'; sub.mkdir(parents=True)
        git(sub, 'init', '-q'); git(sub, 'config', 'user.email', 'fixture@example.invalid'); git(sub, 'config', 'user.name', 'Fixture')
        (sub / 'source.txt').write_text('pinned\n'); git(sub, 'add', '.'); git(sub, 'commit', '-qm', 'pinned')
        pinned = rev(sub, 'HEAD')
        git(repo, 'add', 'crates'); git(repo, 'update-index', '--add', '--cacheinfo', '160000,' + pinned + ',vendor/fixture')
        git(repo, 'commit', '-qm', 'base'); base = rev(repo, 'HEAD'); base_tree = rev(repo, 'HEAD^{tree}')
        (static / 'app.js').write_text('baseline\n'); git(repo, 'add', '.'); bt = git(repo, 'write-tree').decode().strip()
        baseline = root / 'baseline.patch'; baseline.write_bytes(git(repo, 'diff', '--cached', '--full-index', 'HEAD'))
        (static / 'app.js').write_text('candidate\n'); (script / 'test_webui_qh_sample.py').write_text('pass\n'); git(repo, 'add', '.')
        candidate = root / 'candidate.patch'; candidate.write_bytes(git(repo, 'diff', '--cached', '--full-index', 'HEAD'))
        bs, cs = sha256(baseline.read_bytes()), sha256(candidate.read_bytes())
        kw = dict(base=base, base_tree=base_tree, baseline_sha=bs, baseline_tree=bt, baseline_paths=1)
        checks = []
        def expect(name, fn):
            fn(); checks.append(name)
        def rejects(name, fn, match):
            try:
                fn()
            except ValueError as exc:
                require(match in str(exc), name + ': wrong rejection: ' + str(exc)); checks.append(name)
            else:
                raise AssertionError(name + ': accepted')
        def run(**overrides):
            return compare(repo, baseline, candidate, overrides.pop('candidate_sha', cs), **dict(kw, **overrides))
        index_path = repo / '.git/index'; old_index = index_path.read_bytes(); old_status = git(repo, 'status', '--porcelain')
        def good():
            result = run(); require(result['candidate_paths'] == 2 and len(result['changed_since_baseline']) == 2, 'Wrong comparison counts')
            require(index_path.read_bytes() == old_index and git(repo, 'status', '--porcelain') == old_status, 'Normal checkout/index changed')
        expect('exact baseline/candidate comparison, index untouched', good)
        expect('complete worktree matches candidate', lambda: run(check_worktree=True))
        def link_metadata():
            entries = tree_entries(repo, base_tree)
            require(entries['vendor/fixture'] == ('160000', pinned), 'Gitlink mode or OID lost')
            require(pinned + ' missing' in git(repo, 'cat-file', '--batch-check', data=(pinned+'\n').encode()).decode(), 'Fixture unexpectedly contains submodule commit in parent')
            check_objects(repo, entries)
            require(run()['base_gitlinks'] == {'vendor/fixture': pinned}, 'Wrong gitlink report')
        expect('external gitlink object not required in parent; pointer retained', link_metadata)
        moved = root / 'uninitialized-submodule'
        sub.rename(moved); sub.mkdir()
        try:
            rejects('uninitialized submodule rejected', lambda: run(check_worktree=True), 'Submodule not initialized')
        finally:
            sub.rmdir(); moved.rename(sub)
        (sub / 'source.txt').write_text('changed\n')
        try:
            rejects('dirty tracked submodule rejected', lambda: run(check_worktree=True), 'Submodule dirty')
        finally:
            git(sub, 'restore', 'source.txt')
        (sub / 'extra.txt').write_text('untracked\n')
        try:
            rejects('untracked submodule source rejected', lambda: run(check_worktree=True), 'Submodule dirty')
        finally:
            (sub / 'extra.txt').unlink()
        git(sub, 'commit', '--allow-empty', '-qm', 'wrong revision')
        wrong = rev(sub, 'HEAD')
        try:
            rejects('wrong submodule HEAD rejected', lambda: run(check_worktree=True), 'Submodule HEAD mismatch')
            # Even an otherwise valid cumulative patch cannot change a gitlink.
            link_patch = ('diff --git a/vendor/fixture b/vendor/fixture\nindex ' + pinned + '..' + wrong + ' 160000\n--- a/vendor/fixture\n+++ b/vendor/fixture\n@@ -1 +1 @@\n-Subproject commit ' + pinned + '\n+Subproject commit ' + wrong + '\n').encode()
            rejects('gitlink modification rejected', lambda: patch_entries(link_patch), 'unsupported index')
        finally:
            git(sub, 'checkout', '--detach', pinned)
        expect('restored pinned clean submodule accepted', lambda: run(check_worktree=True))
        rejects('wrong HEAD rejected', lambda: run(base=ZERO), 'Wrong pinned HEAD')
        rejects('wrong baseline hash rejected', lambda: run(baseline_sha='0'*64), 'Frozen v0.32.6 SHA')
        rejects('wrong baseline tree rejected', lambda: run(baseline_tree=ZERO), 'tree/path count mismatch')
        rejects('wrong candidate SHA rejected', lambda: run(candidate_sha='0'*64), 'Candidate SHA')
        original = candidate.read_bytes()
        def variant(raw, reason, name):
            candidate.write_bytes(raw)
            try:
                rejects(name, lambda: run(candidate_sha=sha256(raw)), reason)
            finally:
                candidate.write_bytes(original)
        variant(original.replace(b'+candidate\n', b'+tampered\n'), 'Applied tree differs', 'valid-looking headers with altered hunk rejected')
        variant(original+original, 'Duplicate patch path', 'duplicate diff rejected')
        variant(original.replace(b'diff --git a/crates/', b'diff --git a/../crates/', 1), 'Unsupported diff header', 'unsafe path rejected')
        variant(baseline.read_bytes(), 'identical', 'baseline substituted for candidate rejected')
        (static / 'index.html').write_text('changed protected scope\n'); git(repo, 'add', '.')
        variant(git(repo, 'diff', '--cached', '--full-index', 'HEAD'), 'Out-of-scope', 'protected HTML change rejected')
        (static / 'index.html').write_text('unchanged\n'); (static / 'app.js').write_text('worktree mismatch\n')
        rejects('worktree drift rejected', lambda: run(check_worktree=True), 'Worktree blob mismatch')
        (static / 'app.js').write_text('candidate\n'); (script / 'extra.py').write_text('pass\n')
        rejects('extra source rejected', lambda: run(check_worktree=True), 'Unexpected source inputs'); (script / 'extra.py').unlink()
        # Synthetic report only: exercise the verifier without claiming real runner results.
        from webui_qh_run_evidence import snapshot, patch_postimages
        from run_webui_qh_checks import build_tasks
        logs = root / 'logs'; logs.mkdir(); gates = list(build_tasks())
        results = []
        for name in gates:
            log = logs / (name + '.log'); log.write_bytes(b'fixture only\n')
            results.append({'gate': name, 'status': 'PASS', 'exit_code': 0, 'log_sha256': sha256(log.read_bytes())})
        snap = snapshot(repo)
        report = {'scope': 'full_local', 'gate_inventory': gates, 'total': len(gates), 'passed': len(gates),
                  'results': results, 'snapshot_before': snap, 'snapshot_after': snap,
                  'patch': patch_postimages(repo, original)}
        summary = logs / 'summary.json'; summary.write_text(json.dumps(report))
        expect('synthetic complete summary accepted', lambda: verify_summary(repo, candidate, summary))
        alias = logs / 'alias.json'; alias.symlink_to(summary)
        rejects('summary symlink rejected', lambda: verify_summary(repo, candidate, alias), 'Summary must be a regular file')
        (logs / (gates[0] + '.log')).write_bytes(b'tampered\n')
        rejects('changed gate log rejected', lambda: verify_summary(repo, candidate, summary), 'Log missing or changed')
        (logs / (gates[0] + '.log')).write_bytes(b'fixture only\n')
        report['scope'] = 'selected'; summary.write_text(json.dumps(report))
        rejects('selected gate summary rejected', lambda: verify_summary(repo, candidate, summary), 'Incomplete or selected gate inventory')
        # Remove one required object from a synthetic repository, not a real checkout.
        oid = rev(repo, 'HEAD:crates/michi-api/static/index.html'); object_path = repo / '.git/objects' / oid[:2] / oid[2:]
        object_raw = object_path.read_bytes(); object_path.unlink()
        try:
            rejects('missing authentic object rejected', run, 'Missing or non-blob Git objects')
        finally:
            object_path.write_bytes(object_raw)
    print(f'{len(checks)}/{len(checks)} promotion controls PASS: ' + '; '.join(checks))


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('--repo', type=Path, default=Path.cwd())
    p.add_argument('--baseline', type=Path); p.add_argument('--candidate', type=Path); p.add_argument('--candidate-sha256')
    p.add_argument('--summary', type=Path, help='Full runner summary; without it only structural comparison is performed')
    p.add_argument('--self-test', action='store_true')
    args = p.parse_args()
    if args.self_test:
        self_test(); return 0
    if not (args.baseline and args.candidate and args.candidate_sha256 and re.fullmatch('[0-9a-f]{64}', args.candidate_sha256)):
        p.error('supply --baseline, --candidate, and exact --candidate-sha256 from the plan')
    try:
        result = compare(args.repo, args.baseline, args.candidate, args.candidate_sha256, check_worktree=bool(args.summary))
        if args.summary:
            require(Path(__file__).resolve().parent == args.repo.resolve() / 'scripts', 'Run summary verification from the applied candidate scripts directory')
            result.update(verify_summary(args.repo.resolve(), args.candidate, args.summary))
        else:
            result['regression_evidence_eligible'] = False
        result['promotion_performed'] = False
        print(json.dumps(result, indent=2)); return 0
    except (ValueError, OSError, UnicodeError, KeyError) as exc:
        print(json.dumps({'regression_evidence_eligible': False, 'promotion_performed': False, 'error': str(exc)}, indent=2)); return 1


if __name__ == '__main__':
    raise SystemExit(main())
