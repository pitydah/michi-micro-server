#!/usr/bin/env python3
"""Verify the cumulative patch against its authentic base without touching HEAD,
working tree, normal index, or repository object store. Run from the target repo:
python scripts/test_webui_qh_base_gate.py /path/to/MICHI_WEBUI_KILLCRITIC_CUMULATIVE.patch
The script must be available separately or in an uncommitted applied tree.
"""
from pathlib import Path
import argparse, os, re, subprocess, tempfile

BASE='a9df2bf6b5e8119feb89dd38dd24e89d155cf4e6'
BLOBS={
 'tests/e2e/test_r1732_live_refresh_debounce.mjs':'01ead768c611e597aa89d39149ee07a594916ef6',
 'tests/e2e/test_r173_pairing_browser_e2e.py':'9a9eaf2451c6b37acf87c26a517068fa5f5e4733',
 'Cargo.lock':'b0c4b79242163a2daa3a2fc31ed794a9c7c89c0b',
 'crates/michi-api/Cargo.toml':'ab083f4d179be37779a43845b37350096c30eb35',
 'crates/michi-api/src/scrobble.rs':'69aa2dcd5d39105a38b49877f8c763ce58252193',
 'crates/michi-api/src/lib.rs':'fb1830b3c17d498b17b690e476d69b941afe8692',
 'crates/michi-api/src/static_files.rs':'660cd3fe24daeb30fd617078e6d2805ef124952a',
 'crates/michi-api/src/routes/v1/settings.rs':'043c167a078971a9ff46c8ec2925c014d400e195',
 'crates/michi-api/static/app.js':'4cdbfb3419498ab97d65d673b29ca41db68b5b0c',
 'crates/michi-api/static/index.html':'16110a4cbeaf584bbfb9fca6b37ae63287a5dedf',
 'crates/michi-api/static/styles.css':'48e65e611d99ea7db730dfd7dc13f122e93269b7',
 **{'crates/michi-api/static/i18n/'+lang+'.json':sha for lang,sha in {
 'en':'749ec66a4279ccf9ac6fadbd69f6a32c4de41777','es':'b728b7487d722ed92fd78daa68983b3a1abc5d62',
 'pt':'a835ae4d37928fd5d5592bb4028bc9d5de155898','de':'273af0642681b524b96158726a3738129bdcd006',
 'fr':'45f90764ac1d690260a83daba2dcca275abd74f0','it':'02a759762b863cdb7f42614c58eab39788da64fa',
 'ru':'bd4b7d5382e59d77d22428c76796ed040c9797e2','zh':'91f0b19e57d25b81d16e77b26d007fb499aa1ebe',
 'ja':'f96ec9d37c98d18405ed2911aa4bd02bdce6007c'}.items()}}

def git(repo,*args,env=None):
    return subprocess.run(['git','-C',str(repo),*args],env=env,check=True,stdout=subprocess.PIPE,stderr=subprocess.PIPE,text=True).stdout.strip()

def verify(repo,patch,base=BASE,blobs=BLOBS):
    repo=Path(repo).resolve();patch=Path(patch).resolve(strict=True)
    if git(repo,'rev-parse','HEAD')!=base:raise RuntimeError('HEAD differs from the pinned base; rebase explicitly, never force.')
    for path,expected in blobs.items():
        if git(repo,'rev-parse',base+':'+path)!=expected:raise RuntimeError('Base blob mismatch: '+path)
    expected_tree=git(repo,'rev-parse',base+'^{tree}')
    # A provisional unsealed diff must not pass this canonical promotion gate.
    sections=re.split(r'(?=^diff --git )',patch.read_text(),flags=re.M)[1:]
    if not sections:raise RuntimeError('No diff sections')
    entries={}
    for section in sections:
        line=section.splitlines()[0]
        match=re.fullmatch(r'diff --git a/([^\n]+) b/([^\n]+)',line)
        index=re.search(r'^index ([0-9a-f]{40})\.\.([0-9a-f]{40})(?: [0-7]+)?$',section,re.M)
        if not match or match[1]!=match[2] or not index:raise RuntimeError('Unsealed or unsupported diff section: '+line)
        path=match[1]
        if path in entries:raise RuntimeError('Duplicate diff path: '+path)
        before,after=index.groups();entries[path]=(before,after)
        if before!='0'*40 and git(repo,'rev-parse',base+':'+path)!=before:raise RuntimeError('Preimage mismatch: '+path)
    objects=Path(git(repo,'rev-parse','--git-path','objects'));objects=(repo/objects).resolve() if not objects.is_absolute() else objects.resolve()
    with tempfile.TemporaryDirectory(prefix='michi-qh-gate-') as tmp:
        tmp=Path(tmp);isolated=tmp/'objects';isolated.mkdir()
        env=dict(os.environ,GIT_INDEX_FILE=str(tmp/'index'),GIT_OBJECT_DIRECTORY=str(isolated),GIT_ALTERNATE_OBJECT_DIRECTORIES=str(objects))
        git(repo,'read-tree',base,env=env)
        git(repo,'apply','--cached','--whitespace=error','--check',str(patch),env=env)
        git(repo,'apply','--cached','--whitespace=error',str(patch),env=env)
        patched=git(repo,'write-tree',env=env)
        if patched==expected_tree:raise RuntimeError('Patch does not change the tree')
        for path,(_,after) in entries.items():
            if after=='0'*40:
                try:git(repo,'rev-parse',':'+path,env=env)
                except subprocess.CalledProcessError:pass
                else:raise RuntimeError('Deleted path still present: '+path)
            elif git(repo,'rev-parse',':'+path,env=env)!=after:raise RuntimeError('Postimage mismatch: '+path)
        git(repo,'apply','--cached','--whitespace=error','--reverse','--check',str(patch),env=env)
        git(repo,'apply','--cached','--whitespace=error','--reverse',str(patch),env=env)
        if git(repo,'write-tree',env=env)!=expected_tree:raise RuntimeError('Reverse did not restore the exact base tree')
    print('PASS: pinned base blobs, cached apply/check/reverse, exact restored Git tree; normal index and worktree untouched.')

def self_test():
    with tempfile.TemporaryDirectory(prefix='michi-qh-gate-selftest-') as tmp:
        root=Path(tmp);repo=root/'repo';repo.mkdir();git(repo,'init','-q');git(repo,'config','user.email','fixture@example.invalid');git(repo,'config','user.name','Fixture')
        f=repo/'a.txt';f.write_text('alpha\nbeta\n');git(repo,'add','a.txt');git(repo,'commit','-qm','base');base=git(repo,'rev-parse','HEAD');blob=git(repo,'rev-parse','HEAD:a.txt');f.write_text('alpha\nchanged\n');(repo/'new.txt').write_text('new\n');git(repo,'add','-N','new.txt')
        patch=root/'sample.patch';patch.write_text(subprocess.check_output(['git','-C',str(repo),'diff','--full-index','--binary'],text=True));before=git(repo,'status','--porcelain');index=(repo/'.git/index').read_bytes();verify(repo,patch,base,{'a.txt':blob})
        if git(repo,'status','--porcelain')!=before or (repo/'.git/index').read_bytes()!=index or f.read_text()!='alpha\nchanged\n':raise AssertionError('Normal checkout was changed')
        try:verify(repo,patch,'0'*40,{'a.txt':blob})
        except RuntimeError:pass
        else:raise AssertionError('Wrong base accepted')
        original=patch.read_text();patch.write_text(re.sub(r'^index [^\n]+\n','',original,count=1,flags=re.M))
        try:verify(repo,patch,base,{'a.txt':blob})
        except RuntimeError as exc:
            if 'Unsealed' not in str(exc):raise
        else:raise AssertionError('Unsealed patch accepted')
        patch.write_text(re.sub(r'(^index [0-9a-f]{40}\.\.)[0-9a-f]{40}',lambda m:m[1]+'1'*40,original,count=1,flags=re.M))
        try:verify(repo,patch,base,{'a.txt':blob})
        except RuntimeError as exc:
            if 'Postimage mismatch' not in str(exc):raise
        else:raise AssertionError('False postimage hash accepted')
    print('SELF-TEST PASS (synthetic repository only)')

if __name__=='__main__':
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('patch',nargs='?');parser.add_argument('--repo',default='.');parser.add_argument('--self-test',action='store_true');args=parser.parse_args()
    if args.self_test:self_test()
    elif args.patch:verify(args.repo,args.patch)
    else:parser.error('provide the cumulative patch path or --self-test')
