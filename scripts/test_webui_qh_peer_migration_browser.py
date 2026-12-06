"""Actual settings UI and persistence controller; server API simulated, no networking."""
import os,json
from pathlib import Path
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML,CSS,JS,CATALOG

SETUP='''()=>{_i18n=window.catalog;_currentLang='en';AuthSession.state='authenticated';AuthSession.user={username:'fixture'};window.calls=[];
 const initial=['node.local:19090','wss://SECURE.local/api/sync','https://secure.local:443','https://alice:SECRET@invalid.local','http://node.local:19090'];
 window.disk=initial.slice();window.boot=initial.slice();window.fail=false;window.ignoreWrite=false;window.lock=false;window.race=false;window.revision=()=>{let n=2166136261;for(const c of JSON.stringify(disk))n=Math.imul(n^c.charCodeAt(0),16777619)>>>0;return n.toString(16).padStart(8,'0').repeat(8)};
 window.getCanonicalServerVersion=async()=> 'fixture'; window.updateScrobbleStatusUI=()=>{};
 MichiAPI.settings=async()=>({port:19090,active:{sync_peers:boot.slice()},configured:{sync_peers:disk.slice()},sync_peers:boot.slice(),pending_restart_fields:JSON.stringify(boot)!==JSON.stringify(disk)?['sync_peers']:[],restart_required:JSON.stringify(boot)!==JSON.stringify(disk),env_overrides:lock?['sync_peers']:[],effective_sources:{},sync_peers_revision:revision()});
 MichiAPI.getScrobbleStatus=async()=>({});MichiAPI.modules=async()=>({modules:[]});
 MichiAPI.updateSettings=async body=>{calls.push(JSON.parse(JSON.stringify(body)));if(race){disk.push('https://racing.local');race=false;}if(body.expected_sync_peers_revision!==revision())throw Error('409 SETTINGS_CONFLICT');if(fail)throw Error('private backend error');if(!ignoreWrite)disk=body.sync_peers.slice();return {status:'settings_updated'}};
 for(const n of ['loadRoomGroups','loadDiagnostics','loadJobs','loadIntegrations','discoverDevices','startDevicePolling','checkUpdateStatus'])window[n]=()=>{};
 currentSection='settings';document.querySelectorAll('.section-page').forEach(el=>el.classList.toggle('hidden',el.id!=='page-settings'));switchSettingsTab('advanced');applyI18n();return loadSettings();}'''

def main():
  with sync_playwright() as p:
    browser=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox']);n=0
    for width in (320,1440):
      for theme in ('light','dark'):
        page=browser.new_page(viewport={'width':width,'height':900});errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort());page.set_content(HTML);page.add_style_tag(content=CSS)
        page.evaluate("Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}})")
        page.evaluate('([theme,cat])=>{document.documentElement.dataset.theme=theme;window.catalog=cat}',[theme,CATALOG]);page.add_script_tag(content=JS);assert page.evaluate(SETUP)
        list_el=page.locator('#settings-peers-list');button=list_el.locator('[data-qh-peer-action="migrate"]')
        assert 'SECRET' not in list_el.inner_text() and 'alice' not in list_el.inner_text()
        assert page.locator('#qh-add-peer').is_disabled() and button.is_enabled()
        button.click();assert 'https://secure.local' in page.locator('#modal-message').inner_text() and 'SECRET' not in page.locator('#modal-message').inner_text()
        page.locator('#modal-overlay [data-i18n="common.cancel"]').click();assert page.evaluate('calls.length')==0
        # Concurrent external change after confirmation dialog opened: preflight blocks PUT.
        button.click();page.evaluate("disk.push('http://external.local')");page.locator('#modal-confirm-btn').click();page.wait_for_function('!qhSettingsBusy');assert page.evaluate('calls.length')==0
        assert page.locator('#qh-state-sync_peers').inner_text().find(CATALOG['qh.settings.error'])>=0
        page.locator('#qh-state-sync_peers button').last.click()
        # Transport failure retains draft, and only a deliberate retry may submit again.
        page.evaluate('fail=true');button.click();page.locator('#modal-confirm-btn').click();page.wait_for_function('!qhSettingsBusy');assert page.evaluate('calls.length')==1
        assert page.evaluate('qhSettingsDraft.error') and 'SECRET' not in list_el.inner_text() and button.is_disabled()
        page.evaluate('fail=false');page.locator('#qh-state-sync_peers button').first.click();page.wait_for_function('!qhSettingsBusy&&qhSettingsDraft===null');assert page.evaluate('calls.length')==2
        assert page.evaluate('calls.every(c=>/^[a-f0-9]{64}$/.test(c.expected_sync_peers_revision)&&!JSON.stringify(c).includes("SECRET"))')
        assert page.evaluate('disk')==['http://node.local:19090','https://secure.local','http://external.local']
        assert button.count()==0 and page.locator('#qh-add-peer').is_enabled()
        assert page.locator('#settings-restart-banner').is_visible()
        # A successful receipt without persisted readback is not accepted as migration.
        page.evaluate("async()=>{disk=['wss://again.local'];ignoreWrite=true;await loadSettings()}");button.click();page.locator('#modal-confirm-btn').click();page.wait_for_function('!qhSettingsBusy');assert page.evaluate('calls.length')==3
        assert page.evaluate('qhSettingsDraft.error && qhSettingsDraft.unverified') and button.is_disabled()
        assert page.evaluate('disk')==['wss://again.local'];page.locator('#qh-state-sync_peers button').last.click();page.evaluate('ignoreWrite=false')
        # Race after preflight GET but before the PUT: server precondition refuses the stale write.
        page.evaluate("async()=>{disk=['wss://race.local'];race=true;await loadSettings()}");button.click();page.locator('#modal-confirm-btn').click();page.wait_for_function('!qhSettingsBusy');assert page.evaluate('calls.length')==4
        assert page.evaluate('disk')==['wss://race.local','https://racing.local'];assert page.evaluate('qhSettingsDraft.error');page.locator('#qh-state-sync_peers button').last.click()
        # Env lock refuses editing, including the explicit migration button.
        page.evaluate("async()=>{disk=['wss://locked.local'];boot=disk.slice();lock=true;await loadSettings()}");assert button.is_disabled()
        page.evaluate("async()=>{lock=false;await loadSettings()}");button.click();page.evaluate("AuthSession.state='anonymous';resetQhSettings()");page.locator('#modal-confirm-btn').click();assert page.evaluate('calls.length')==4
        assert not errors,(width,theme,errors);page.close();n+=1
    browser.close();print(f'PASS {n} migration browser scenes: cancel, preflight conflict, failure, deliberate retry, readback, env lock and session loss')
if __name__=='__main__':main()
