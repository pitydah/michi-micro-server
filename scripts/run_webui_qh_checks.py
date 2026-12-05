#!/usr/bin/env python3
"""Local regression runner; no Cargo, network, deployment or hardware certification."""
import argparse, concurrent.futures, json, os, platform, shutil, subprocess, sys, time
from webui_qh_run_evidence import clean_env, digest, evaluate, fresh_logs, patch_postimages, snapshot, write_json
from pathlib import Path
ROOT=Path(__file__).resolve().parents[1]
NODE=('chains','devices','handoff','home_pin_locale','k09','locale','mutations','output','ownership','peer_migration','preferences','queue','services','settings_cas')
BROWSER=('adversarial','chains_browser','compat_browser','design_browser','devices_browser','diagnostic_locale','discovery_browser','icons_browser','legacy_locale','link','modal_browser','music','peer_migration_browser','populated_locale','preferences_browser','queue_browser','refinement_browser','reflow','result_locale','services_browser','shell','static_actions','dynamic_actions','presentation_browser','cascade_browser','extreme_reflow','lifecycle','resource_ownership','resource_soak','catalog_scale','catalog_refresh','render_budget','status_continuity','link_device_continuity','library_resources','shell_accessibility')

def build_tasks():
    node=['scripts/test_webui_qh_'+name+'.mjs' for name in NODE]
    browser=['scripts/test_webui_qh_'+name+'.py' for name in BROWSER]
    tasks={'syntax':['node','--check','crates/michi-api/static/app.js'],
           'node':['node','--test',*node],
           'r1732_live_refresh':['node','--test','tests/e2e/test_r1732_live_refresh_debounce.mjs'],
           'locale_inventory':[sys.executable,'scripts/test_webui_qh_locale_inventory.py'],
           'finalfix_contract':[sys.executable,'scripts/test_webui_qh_finalfix_contract.py'],
           'official_contracts':[sys.executable,'scripts/check_webui_action_contracts.py'],
           'css_bundle':[sys.executable,'scripts/build_webui_qh_css.py','--check'],
           'js_bundle':[sys.executable,'scripts/build_webui_qh_js.py','--check'],
           'dependency_ownership':['node','--expose-internals','scripts/audit_webui_qh_dependencies.cjs','--check'],
           'base_gate_selftest':[sys.executable,'scripts/test_webui_qh_base_gate.py','--self-test'],
           'release_evidence':[sys.executable,'scripts/webui_qh_run_evidence.py','--self-test'],
           'promotion_selftest':[sys.executable,'scripts/verify_webui_qh_promotion.py','--self-test'],
           **{name:[sys.executable,path] for name,path in zip(BROWSER,browser)}}
    return tasks

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--chromium',default=shutil.which('chromium'))
    parser.add_argument('--jobs',type=int,default=2)
    parser.add_argument('--timeout',type=int,default=300)
    parser.add_argument('--logs',type=Path,required=True)
    parser.add_argument('--only',nargs='+',help='Named gates; selected runs are never full runs.')
    parser.add_argument('--patch',type=Path,help='Exact cumulative patch; incomplete postimages prevent a certification seal.')
    a=parser.parse_args()
    if a.jobs<1 or a.timeout<1:parser.error('jobs and timeout must be positive')
    try:logs=fresh_logs(a.logs,ROOT)
    except ValueError as exc:parser.error(str(exc))
    env=clean_env(os.environ)
    if a.chromium:
        for key in ['MICHI_CHROMIUM','CHROMIUM','CHROMIUM_PATH','CHROMIUM_EXECUTABLE']:env[key]=a.chromium
    tasks=build_tasks();expected=list(tasks)
    missing=[arg for cmd in tasks.values() for arg in cmd[1:] if arg.startswith(('scripts/','tests/','crates/')) and not (ROOT/arg).is_file()]
    if missing:print('Missing gate inputs (diagnostic run): '+', '.join(sorted(set(missing))),flush=True)
    before=snapshot(ROOT)
    patch_raw=a.patch.read_bytes() if a.patch else None
    patch_before=patch_postimages(ROOT,patch_raw) if patch_raw is not None else None
    if patch_before and patch_before['mismatches']:raise SystemExit('Patch does not match the test tree: '+str(patch_before['mismatches']))
    if a.only:
        if not set(a.only)<=tasks.keys():parser.error('unknown gate')
        tasks={name:tasks[name] for name in dict.fromkeys(a.only)}
    def run(entry):
        name,cmd=entry;start=time.monotonic();path=logs/(name+'.log')
        with path.open('x') as log:
            try:
                code=subprocess.run(cmd,cwd=ROOT,env=env,stdout=log,stderr=subprocess.STDOUT,timeout=a.timeout,check=False).returncode
                status='PASS' if code==0 else 'FAIL'
            except subprocess.TimeoutExpired:code=None;status='TIMEOUT'
            except OSError as err:log.write(str(err));code=None;status='ERROR'
        result={'gate':name,'status':status,'exit_code':code,'seconds':round(time.monotonic()-start,2),'log':path.name,'log_sha256':digest(path.read_bytes())}
        print(json.dumps(result),flush=True);return result
    with concurrent.futures.ThreadPoolExecutor(max_workers=a.jobs) as pool:results=list(pool.map(run,tasks.items()))
    after=snapshot(ROOT)
    patch_after=patch_postimages(ROOT,a.patch.read_bytes()) if a.patch else None
    summary={'scope':'selected' if a.only else 'full_local','results':results,'passed':sum(r['status']=='PASS' for r in results),'total':len(results),'gate_inventory':expected,'snapshot_before':before,'snapshot_after':after,'patch':patch_before,'environment':{'python':platform.python_version(),'platform':platform.platform(),'chromium':a.chromium,'jobs':a.jobs,'timeout':a.timeout}}
    summary['evidence']=evaluate(summary,expected,logs,patch_after,after)
    if before!=after or patch_before!=patch_after:
        summary['evidence']['eligible']=False
        summary['evidence']['issues'].append('Inputs changed during execution')
    write_json(logs/'summary.json',summary)
    print(f"{summary['passed']}/{summary['total']} gates PASS ({summary['scope']}); external integration not run",flush=True)
    if before!=after or patch_before!=patch_after:return 1
    if a.patch and not a.only and not summary['evidence']['eligible']:return 1
    return 0 if summary['passed']==summary['total'] else 1
if __name__=='__main__':raise SystemExit(main())
