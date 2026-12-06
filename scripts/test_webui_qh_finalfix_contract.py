#!/usr/bin/env python3
"""Mandatory local subset of the official action checker; live endpoints/test corpus require a full checkout."""
from check_webui_action_contracts import (load_manifest, load_registry, inspect_html, inspect_js,
    check_handler_authorization, check_html_handlers, check_static_action_bindings,
    check_banned_endpoints, check_empty_catches)
from check_i18n_parity import extract_js_referenced_keys

def main():
    actions=load_manifest()['actions'];registry=load_registry()['actions'];html=inspect_html();js=inspect_js()
    assert len(actions)==len(registry)==94 and {a['id'] for a in actions}==set(registry)
    errors=[];protected=conditional=0
    for a in actions:
        r=registry[a['id']];assert all(r[k]==a.get(k) for k in ('auth','auth_condition','frontend_handler')) and r['test_id']==a['test']
        violations,p,c=check_handler_authorization(a,js['js']);errors+=violations;protected+=p;conditional+=c
    errors+=check_html_handlers(html,actions)+check_static_action_bindings(html['html'],js['js'],actions)
    errors+=check_banned_endpoints(js['js'],html['html'])+check_empty_catches(js['js'])
    assert not errors,errors
    # Negative controls: the shared checker must still reject missing or late guards and empty catches.
    a={'id':'negative','frontend_handler':'demo','auth':'protected'}
    assert check_handler_authorization(a,'function demo(){MichiAPI.write();}')[0]
    assert check_handler_authorization(a,'function demo(){MichiAPI.write();if(!canPerformProtectedAction())return;}')[0]
    assert not check_handler_authorization(a,'function demo(){if(!canPerformProtectedAction())return;MichiAPI.write();}')[0]
    assert check_empty_catches('Promise.reject().catch(()=>{});')
    # Check the canonical literal/prefix distinction and fail closed on unknown families.
    assert extract_js_referenced_keys("t('missing.literal')") == {'missing.literal'}
    dynamic=extract_js_referenced_keys("t('qh.scan.'+state)")
    assert 'qh.scan.reported' in dynamic and 'qh.scan.' not in dynamic
    try:
        extract_js_referenced_keys("t('new.family.'+state)")
    except ValueError:
        pass
    else:
        raise AssertionError('Unknown dynamic locale family accepted')
    print(f'PASS {len(actions)} manifest/registry entries, {protected} protected and {conditional} conditional structural guards; no silent catch, banned endpoint or static binding discrepancy; seven negative/positive controls. Full checkout checker remains required.')
if __name__=='__main__':main()
