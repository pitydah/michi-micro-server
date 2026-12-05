#!/usr/bin/env python3
"""Local reproducibility evidence; not a signature, complete checkout, or runtime certification."""
import argparse
import hashlib
import json
import os
import re
import stat
import tempfile
from pathlib import Path, PurePosixPath

ROOTS=('crates','scripts','tests','spec','docs','.cargo','.github/workflows')
ROOT_FILES=('Cargo.toml','Cargo.lock','rust-toolchain.toml','rust-toolchain')
OVERRIDES={'PYTHONOPTIMIZE','PYTHONPATH','PYTHONHOME','PYTHONSTARTUP','PYTHONPYCACHEPREFIX','PYTEST_ADDOPTS','NODE_OPTIONS','NODE_PATH'}
HEX=r'[0-9a-f]{40}'


def digest(data):
    return hashlib.sha256(data).hexdigest()


def blob(data):
    return hashlib.sha1(b'blob '+str(len(data)).encode()+b'\0'+data).hexdigest()


def clean_env(env):
    result={k:v for k,v in env.items() if k not in OVERRIDES and not k.startswith(('MICHI_QH_','MICHI_WEBUI_'))}
    result['PYTHONDONTWRITEBYTECODE']='1'
    result['PYTHONNOUSERSITE']='1'
    return result


def fresh_logs(path,root):
    path=Path(path).absolute()
    if path.is_symlink():raise ValueError('Log directory must not be a symlink')
    path=path.resolve();root=Path(root).resolve()
    if path==root or any(path.is_relative_to(root/x) for x in ROOTS):raise ValueError('Logs must be outside source inputs')
    path.mkdir(parents=True,exist_ok=True)
    if any(path.iterdir()):raise ValueError('Log directory must be empty; retain old evidence separately')
    # Claim the directory exclusively; concurrent runners cannot overwrite each other.
    try:
        with (path/'.run-claimed').open('x') as f:f.write('Michi WebUI regression run\n')
    except FileExistsError as exc:raise ValueError('Log directory is already claimed') from exc
    return path


def safe_path(root,name):
    pure=PurePosixPath(name)
    if not re.fullmatch(r'[A-Za-z0-9_.\-/]+',name) or pure.is_absolute() or pure.as_posix()!=name or any(x in ('.','..','.git') for x in pure.parts):
        raise ValueError('Unsafe or unsupported patch path: '+name)
    path=Path(root)
    for component in pure.parts:
        path=path/component
        if path.is_symlink():raise ValueError('Symlink in patch path: '+name)
    return path


def patch_postimages(root,raw):
    """Check every supported, full-index, same-path section; absent files are diagnostic only."""
    chunks=re.split(rb'(?=^diff --git )',raw,flags=re.M)
    if chunks[0] or len(chunks)<2:raise ValueError('Patch must begin with a diff section')
    seen=set();verified=[];missing=[];mismatches=[]
    for section in chunks[1:]:
        lines=section.splitlines()
        if len(lines)<4:raise ValueError('Incomplete diff section')
        head=re.fullmatch(rb'diff --git a/(\S+) b/(\S+)',lines[0])
        if not head or head[1]!=head[2]:raise ValueError('Unsupported diff header')
        name=head[1].decode('ascii');path=safe_path(root,name)
        if name in seen:raise ValueError('Duplicate patch path: '+name)
        seen.add(name)
        index=re.fullmatch(rb'index ([0-9a-f]{40})\.\.([0-9a-f]{40})(?: (100644|100755))?',lines[2] if lines[1].startswith((b'new file mode ',b'deleted file mode ')) else lines[1])
        if not index:raise ValueError('Missing full index: '+name)
        before,after,mode=index.groups();zero=b'0'*40
        if before==zero and after!=zero:
            new=re.fullmatch(rb'new file mode (100644|100755)',lines[1]);
            if not new or mode:raise ValueError('Invalid new-file mode: '+name)
            mode=new[1]
        elif after==zero and before!=zero:
            deleted=re.fullmatch(rb'deleted file mode (100644|100755)',lines[1]);
            if not deleted or mode:raise ValueError('Invalid deleted-file mode: '+name)
            if path.exists():mismatches.append(name+': deleted file exists')
            else:verified.append(name)
            continue
        elif before==zero or not mode:raise ValueError('Unsupported mode/index combination: '+name)
        if not path.exists():missing.append(name);continue
        if not path.is_file():mismatches.append(name+': not a regular file');continue
        actual_mode=b'100755' if path.stat().st_mode & stat.S_IXUSR else b'100644'
        if blob(path.read_bytes()).encode()!=after or actual_mode!=mode:mismatches.append(name+': blob or mode differs');continue
        verified.append(name)
    return {'sha256':digest(raw),'paths':len(seen),'verified':sorted(verified),'missing':sorted(missing),'mismatches':sorted(mismatches),'complete':not missing and not mismatches}


def snapshot(root):
    """Hash the declared source/test scope; generated target files and bytecode are excluded."""
    root=Path(root);files={};absent=[]
    def add(path):
        name=path.relative_to(root).as_posix()
        if path.is_symlink():files[name]={'kind':'symlink','sha256':digest(os.fsencode(os.readlink(path)))}
        elif path.is_file():files[name]={'kind':'file','sha256':digest(path.read_bytes()),'executable':bool(path.stat().st_mode & stat.S_IXUSR)}
    for name in ROOTS:
        base=root/name
        if base.is_symlink():add(base);continue
        if not base.is_dir():absent.append(name);continue
        for folder,dirs,names in os.walk(base,followlinks=False):
            dirs[:]=sorted(d for d in dirs if d not in ('__pycache__','.git','target','node_modules','.pytest_cache'))
            for d in dirs:add(Path(folder)/d)
            for n in sorted(names):
                if not n.endswith(('.pyc','.pyo')):add(Path(folder)/n)
    for name in ROOT_FILES:
        p=root/name
        if p.exists() or p.is_symlink():add(p)
        else:absent.append(name)
    payload={'files':files,'absent_roots':sorted(absent)}
    return {'sha256':digest(json.dumps(payload,sort_keys=True,separators=(',',':')).encode()),**payload}


def evaluate(report,expected,logs,patch,current):
    """Recompute eligibility from recorded gate results and current bytes, never from a PASS label alone."""
    issues=[];results=report.get('results',[]);expected=list(expected)
    names=[r.get('gate') for r in results]
    if report.get('scope')!='full_local' or names!=expected or report.get('gate_inventory')!=expected:issues.append('Incomplete or selected gate inventory')
    if len(set(names))!=len(names) or report.get('total')!=len(expected) or report.get('passed')!=len(expected):issues.append('Gate count mismatch')
    for r in results:
        name=r.get('gate')
        if name not in expected:continue
        path=Path(logs)/(name+'.log')
        if r.get('status')!='PASS' or r.get('exit_code')!=0:issues.append('Gate not passed: '+name)
        if path.is_symlink() or not path.is_file() or digest(path.read_bytes())!=r.get('log_sha256'):issues.append('Log missing or changed: '+name)
    if not patch or not patch['complete'] or report.get('patch')!=patch:issues.append('Patch postimages incomplete or changed')
    if report.get('snapshot_before')!=current or report.get('snapshot_after')!=current:issues.append('Source inventory changed or not captured')
    return {'eligible':not issues,'issues':issues,'scope':'local regression evidence only'}


def write_json(path,value):
    path=Path(path);tmp=path.with_suffix(path.suffix+'.tmp')
    with tmp.open('x',encoding='utf-8') as f:json.dump(value,f,indent=2,sort_keys=True);f.write('\n');f.flush();os.fsync(f.fileno())
    tmp.replace(path)


def self_test():
    with tempfile.TemporaryDirectory() as t:
        root=Path(t)/'repo';root.mkdir();(root/'scripts').mkdir();p=root/'scripts/x.py';p.write_bytes(b'old\n')
        new=b'new\n';raw=f'diff --git a/scripts/x.py b/scripts/x.py\nindex {blob(p.read_bytes())}..{blob(new)} 100644\n--- a/scripts/x.py\n+++ b/scripts/x.py\n@@ -1 +1 @@\n-old\n+new\n'.encode()
        checks=[]
        def expect(name,condition):
            if not condition:raise AssertionError(name)
            checks.append(name)
        def rejects(name,fn):
            try:fn()
            except ValueError:checks.append(name)
            else:raise AssertionError(name)
        expect('stale postimage rejected',not patch_postimages(root,raw)['complete']);p.write_bytes(new)
        patch=patch_postimages(root,raw);expect('matching postimage',patch['complete'])
        p.chmod(0o755);expect('wrong executable mode rejected',not patch_postimages(root,raw)['complete']);p.chmod(0o644)
        p.unlink();expect('missing postimage rejected',patch_postimages(root,raw)['missing']==['scripts/x.py'])
        p.symlink_to('/dev/null');rejects('symlink rejected',lambda:patch_postimages(root,raw));p.unlink();p.write_bytes(new)
        rejects('duplicate section rejected',lambda:patch_postimages(root,raw+raw))
        rejects('unsafe traversal rejected',lambda:patch_postimages(root,raw.replace(b'scripts/x.py',b'../x.py')))
        rejects('abbreviated index rejected',lambda:patch_postimages(root,raw.replace(blob(new).encode(),b'12345')))
        env=clean_env({'PYTHONOPTIMIZE':'1','NODE_OPTIONS':'--require fake','MICHI_QH_BASELINE':'fake','MICHI_WEBUI_LANG':'fake','PATH':'test'})
        expect('assertion and baseline overrides removed',all(k not in env for k in ('PYTHONOPTIMIZE','NODE_OPTIONS','MICHI_QH_BASELINE','MICHI_WEBUI_LANG')) and env['PATH']=='test')
        logs=fresh_logs(Path(t)/'logs',root);rejects('source directory logs rejected',lambda:fresh_logs(root/'scripts/logs',root))
        log=logs/'sample.log';log.write_bytes(b'PASS\n');rejects('stale log directory rejected',lambda:fresh_logs(logs,root))
        current=snapshot(root);report={'scope':'full_local','gate_inventory':['sample'],'total':1,'passed':1,'patch':patch,'snapshot_before':current,'snapshot_after':current,'results':[{'gate':'sample','status':'PASS','exit_code':0,'log_sha256':digest(log.read_bytes())}]}
        expect('complete report eligible',evaluate(report,['sample'],logs,patch,current)['eligible'])
        expect('selected report rejected',not evaluate(dict(report,scope='selected'),['sample'],logs,patch,current)['eligible'])
        expect('missing gate rejected',not evaluate(report,['sample','other'],logs,patch,current)['eligible'])
        expect('nonzero exit rejected',not evaluate(dict(report,results=[dict(report['results'][0],exit_code=1)]),['sample'],logs,patch,current)['eligible'])
        log.write_bytes(b'altered\n');expect('changed log rejected',not evaluate(report,['sample'],logs,patch,current)['eligible']);log.write_bytes(b'PASS\n')
        p.write_bytes(b'newer\n');expect('changed source rejected',not evaluate(report,['sample'],logs,patch,snapshot(root))['eligible'])
        expect('absent patch rejected',not evaluate(report,['sample'],logs,None,current)['eligible'])
        print(f'{len(checks)}/{len(checks)} evidence controls PASS: '+', '.join(checks))


if __name__=='__main__':
    p=argparse.ArgumentParser(description=__doc__);p.add_argument('--self-test',action='store_true');p.add_argument('--verify',type=Path);p.add_argument('--patch',type=Path);p.add_argument('--repo',type=Path,default=Path(__file__).resolve().parents[1]);a=p.parse_args()
    if a.self_test:self_test()
    elif a.verify and a.patch:
        from run_webui_qh_checks import build_tasks
        report=json.loads(a.verify.read_text());verdict=evaluate(report,build_tasks(),a.verify.parent,patch_postimages(a.repo,a.patch.read_bytes()),snapshot(a.repo));print(json.dumps(verdict,indent=2));raise SystemExit(0 if verdict['eligible'] else 1)
    else:p.error('use --self-test or --verify SUMMARY --patch PATCH')
