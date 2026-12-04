#!/usr/bin/env python3
"""Localized historical controls + actual dynamic DOM, with simulated API only."""
import json, os, re
from pathlib import Path
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML, CSS, JS, STATIC

LANGS = ('en','es','pt','de','fr','it','ru','zh','ja')

def unique(pairs):
    result={}
    for key,value in pairs:
        assert key not in result, key
        result[key]=value
    return result

def main():
    catalogs={lang:json.loads((STATIC/'i18n'/f'{lang}.json').read_text(),object_pairs_hook=unique) for lang in LANGS}
    keys=set(catalogs['en']);assert len(keys)>=699
    static=set(re.findall(r'data-i18n(?:-label|-title)?="([^"]+)"',HTML))
    literal=set(re.findall(r"\bt\(\s*['\"]([a-z][\w.]+)['\"]\s*[,)]",JS))
    assert not (static|literal)-keys,(static|literal)-keys
    for lang,catalog in catalogs.items():
        assert set(catalog)==keys
        for key,text in catalog.items():
            assert isinstance(text,str) and text.strip(),(lang,key)
            assert sorted(re.findall(r'\{\w+\}',text))==sorted(re.findall(r'\{\w+\}',catalogs['en'][key])),(lang,key)
    with sync_playwright() as p:
        exe=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium')
        browser=p.chromium.launch(executable_path=exe if Path(exe).exists() else None,args=['--no-sandbox'])
        page=browser.new_page(viewport={'width':390,'height':844});errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda route:route.abort())
        page.set_content(HTML);page.add_style_tag(content=CSS)
        page.evaluate("Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}})")
        page.add_script_tag(content=JS)
        page.evaluate('''()=>{AuthSession.state='authenticated';AuthSession.user={username:'fixture'};window.calls=[];
          MichiAPI.request=async (...a)=>{calls.push(a);throw Error('private backend diagnostic')};
          State.status={status:'ok',database:'connected',uptime_seconds:0};ConnectionStatus.state='online';
          State.currentTrack={id:'11111111-1111-4111-8111-111111111111',title:'$& {name} <img>',artist:'Artist',album:'Album',duration_ms:1};
          window.loadPlaylists=()=>{};window.loadSettings=()=>{};window.loadRoomGroups=()=>{};window.loadEcosystemDevices=()=>{};window.loadHistory=()=>{};window.loadChains=()=>{};window.loadSources=()=>{};window.loadDiagnostics=()=>{};window.loadJobs=()=>{};window.loadIntegrations=()=>{};window.discoverDevices=()=>{};window.startDevicePolling=()=>{};window.checkUpdateStatus=()=>{};
        }''')
        for lang,cat in catalogs.items():
            page.evaluate('''({lang,cat})=>{_currentLang=lang;_i18n=cat;applyI18n()}''',{'lang':lang,'cat':cat})
            assert page.locator('#server-status-label').text_content()==cat['qh.legacy.online']
            assert page.locator('#np-title').text_content()=='$& {name} <img>'
            assert page.locator('#np-source-badge').text_content()==cat['qh.legacy.album']
            assert page.locator('#np-target-badge').text_content()==cat['qh.output.browser']
            assert page.locator('#smart-rule option[value="most_played"]').text_content()==cat['qh.legacy.most_played']
            assert page.locator('#source-url-input').get_attribute('placeholder')==cat['qh.legacy.source_hint']
            assert page.locator('#status-content').text_content().find(cat['qh.legacy.connected'])>=0
            assert page.evaluate("t('qh.legacy.delete_playlist',{name:'$& {n} <img>'})")==cat['qh.legacy.delete_playlist'].replace('{name}','$& {n} <img>')
            assert page.evaluate("(()=>{_i18n.__test='{x} {x} {y}';const result=t('__test',{x:'{y}',y:'$&'});delete _i18n.__test;return result})()")=='{y} {y} $&'
            assert page.evaluate("t('toString')")=='toString'
            # Locale change itself cannot issue a write or fetch; user metadata remains text.
            assert page.evaluate('calls.length')==0
            assert page.locator('#np-title img').count()==0
        assert not errors,errors
        browser.close()
    print(f'PASS {len(LANGS)} dynamic locale switches; {len(keys)} keys/catalog, {len(static)} static keys and {len(literal)} literal t() references; no writes; literal interpolation')

if __name__=='__main__':main()
