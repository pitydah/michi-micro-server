#!/usr/bin/env python3
"""K18 DEV04: historical action selectors resolve to actual DOM controls.
Dispatch and playlist API contracts are exercised with mocked transport, not a live server.
"""
import json, os, re
from pathlib import Path
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML, CSS, JS, CATALOG, STATIC
ROOT=STATIC.parents[2]
A='11111111-1111-4111-8111-111111111111'
B='22222222-2222-4222-8222-222222222222'
P='33333333-3333-4333-8333-333333333333'
D='44444444-4444-4444-8444-444444444444'
IDS=('library.play','library.add_to_queue','library.star','playback.jump_queue','playlists.create','playlists.update','playlists.delete','playlists.export','broadcast.source_delete','broadcast.play_source','broadcast.play_episode','michilink.device_revoke','receivers.discover','rooms.activate','rooms.deactivate','rooms.delete','chains.remove_link','sync.peer_remove','jobs.cancel','library.rate','receivers.auth','home.revoke')

def main():
    manifest={a['id']:a for a in json.loads((ROOT/'spec/v1/webui-actions.json').read_text())['actions']}
    registry=json.loads((ROOT/'tests/webui/action_contract_registry.json').read_text())['actions']
    assert set(manifest)==set(registry) and len(manifest)==94
    assert all(a['frontend_handler']==registry[id]['frontend_handler'] and a['auth']==registry[id]['auth'] and a['test']==registry[id]['test_id'] for id,a in manifest.items())
    assert all('onclick' not in a.get('element','') for a in manifest.values())
    assert not re.search(r'\sstyle\s*=',HTML) and 'style="' not in JS
    count=0;cases=0
    with sync_playwright() as p:
        browser=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox'])
        for width,theme in [(320,'dark'),(1440,'light')]:
            page=browser.new_page(viewport={'width':width,'height':900},reduced_motion='reduce');page.set_default_timeout(7000)
            errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort());page.set_content(HTML);page.add_style_tag(content=CSS)
            page.evaluate("Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}})");page.add_script_tag(content=JS)
            page.evaluate('''({theme,catalog,A,B,P,D})=>{
                document.documentElement.dataset.theme=theme;_i18n=catalog;AuthSession.state='authenticated';AuthSession.user={username:'fixture',is_admin:true};
                window.A=A;window.B=B;window.P=P;window.D=D;window.calls=[];window.writes=[];window.disk=[{id:P,name:'Original',description:'Original description',track_count:1}];window.mode='normal';window.deferred=null;
                window.track={id:A,title:'Long title '+ 'x'.repeat(80),artist:'Artist',album:'Album',duration_ms:123000,starred:false};
                ['loadSettings','loadDiagnostics','loadIntegrations','startDevicePolling','checkUpdateStatus','loadTracks','loadChains','loadHistory','loadDashboard','loadDiscoveryDiagnostics'].forEach(n=>window[n]=()=>{});
                const record=(name,...args)=>{calls.push([name,...args]);return Promise.resolve()};
                window.rateTrack=(id,value)=>record('library.rate',id,value);window.authenticateReceiver=id=>record('receivers.auth',id);window.revokeDevicePrompt=id=>record('home.revoke',id);window.qhPlayTrack=(t,q)=>record('library.play',t.id,q.map(x=>x.id));window.qhAddToQueue=t=>record('library.add_to_queue',t.id);window.qhToggleStar=t=>record('library.star',t.id);window.jumpToQueueItem=(i,id)=>record('playback.jump_queue',i,id);
                window.exportPlaylistM3U=id=>record('playlists.export',id);window.confirmDeletePlaylist=(id,name)=>record('playlists.delete',id,name);
                window.deleteSource=(id,name)=>record('broadcast.source_delete',id,name);window.playSource=id=>record('broadcast.play_source',id);window.playEpisode=(id,pos)=>record('broadcast.play_episode',id,pos);
                window.revokeDevice=(id,name)=>record('michilink.device_revoke',id,name);window.discoverDevices=silent=>record('receivers.discover',silent);
                window.activateRoomGroup=id=>record('rooms.activate',id);window.deactivateRoomGroup=id=>record('rooms.deactivate',id);window.deleteRoomGroup=(id,name)=>record('rooms.delete',id,name);
                window.removeLink=(id,chain)=>record('chains.remove_link',id,chain);window.removeSyncPeer=peer=>record('sync.peer_remove',peer);window.cancelJobAction=id=>record('jobs.cancel',id);
                MichiAPI.sources=async()=>({sources:[{id:A,name:'Radio',stream_type:'radio',enabled:true},{id:B,name:'Podcast',stream_type:'podcast',enabled:true}]});MichiAPI.sourceEpisodes=async()=>({episodes:[{id:D,title:'Episode',position_ms:2345}]});
                MichiAPI.linkDevices=async()=>({devices:[{device_id:D,alias:'Device',revoked:false,online:true}]});MichiAPI.roomGroups=async()=>({groups:[{id:A,name:'Room A',active:false,receiver_ids:['r1']},{id:B,name:'Room B',active:true,receiver_ids:['r2']},{id:D,name:'Unknown',receiver_ids:[]}]});
                MichiAPI.jobs=async()=>({jobs:[{id:'job-1',status:'running'},{id:'job-2',status:'completed'}]});MichiAPI.settings=async()=>({job_max_concurrent:2});
                // Use real client API methods and inspect their actual request body.
                MichiAPI.request=async(path,opts={})=>{
                    if(path==='/api/v1/playlists'&&(!opts.method||opts.method==='GET'))return {playlists:disk.map(x=>({...x}))};
                    if(path==='/api/v1/playlists'&&opts.method==='POST'){
                        writes.push([opts.method,path,structuredClone(opts.body)]);const value={id:D,name:opts.body.name,description:opts.body.description,track_count:0};
                        if(mode==='defer')return await new Promise(r=>deferred=()=>r({playlist:value}));
                        if(mode==='uncertain')return {playlist:value};disk.push(value);return {playlist:value};
                    }
                    if(path.startsWith('/api/v1/playlists/')){const id=path.split('/').at(-1),item=disk.find(x=>x.id===id);if(!item)throw Error('missing');
                        if(opts.method==='PUT'){writes.push([opts.method,path,structuredClone(opts.body)]);Object.assign(item,opts.body);return {status:'ok',playlist:{...item}};}return {playlist:{...item}};
                    }
                    throw Error('unmocked '+path);
                };
                // This fixture explicitly loads the action surfaces; prevent a second,
                // incidental section timer from replacing the node during a click.
                // Production debounce/reconnection are covered by lifecycle and R1732.
                window.fixtureSection=section=>{showSection(section);clearTimeout(qhSectionTimer);qhSectionTimer=null;};
                qhBindStaticActions();qhBindPlaylistEditor();qhBindPlaylistEditor();applyI18n();AuthSession.render();qhTogglePlayer(false);
            }''',{'theme':theme,'catalog':CATALOG,'A':A,'B':B,'P':P,'D':D})
            tested=set()
            static={aid for aid,a in manifest.items() if page.locator(a['element']).count()}
            assert set(manifest)-static<=set(IDS),(set(manifest)-static-set(IDS))
            # Static selectors with dynamic tests still must dispatch correctly; non-static ones must all be tested.
            def click(id,expected,scope=None):
                loc=(scope.locator(manifest[id]['element']) if scope else page.locator(manifest[id]['element'])).first
                assert loc.count() and loc.is_visible() and loc.is_enabled(),(id,width)
                loc.click();assert page.evaluate('calls.at(-1)')==expected,(id,page.evaluate('calls.at(-1)'),expected);tested.add(id)
            page.evaluate("fixtureSection('library');renderTracks([track],'library-table',{kind:'catalog',state:'ready'},[track])")
            row=page.locator('#library-table tr[data-track-id]');click('library.play',['library.play',A,[A]],row)
            if width<=600:row.locator('[data-qh-track-action=more]').click()
            click('library.add_to_queue',['library.add_to_queue',A],row);click('library.star',['library.star',A],row)
            page.evaluate("qhOpenTrackDetail(track)");click('library.rate',['library.rate',A,1],page.locator('#td-modal-body'));page.evaluate('closeTrackDetailModal()')
            page.evaluate("ServerPlayback.outputTarget='browser';renderQueue([track],-1);$('#queue-content').closest('.np-queue')?.classList.remove('hidden');qhTogglePlayer(true)")
            # Queue control may require opening its drawer; render is real even when collapsed.
            loc=page.locator(manifest['playback.jump_queue']['element']).first;assert loc.count()==1
            loc.evaluate('e=>e.click()');assert page.evaluate('calls.at(-1)')==['playback.jump_queue',0,A];tested.add('playback.jump_queue');page.evaluate('qhTogglePlayer(false)')
            page.evaluate("fixtureSection('playlists');loadPlaylists()")
            cards=page.locator('#playlists-list');click('playlists.export',['playlists.export',P],cards);click('playlists.delete',['playlists.delete',P,'Original'],cards)
            # Create actual metadata form with real client serialization and readback.
            page.locator('#qh-playlist-new').click();form=page.locator('#qh-playlist-editor');assert form.is_visible();assert page.evaluate('document.activeElement.id')=='qh-playlist-name'
            name=page.locator('#qh-playlist-name');desc=page.locator('#qh-playlist-description');name.fill(' New playlist ');desc.fill('Description <literal>');page.locator(manifest['playlists.create']['element']).click();page.wait_for_function('qhPlaylistEditor===null&&!qhPlaylistWrite')
            assert page.evaluate('writes[0]')==['POST','/api/v1/playlists',{'name':'New playlist','description':'Description <literal>'}]
            assert 'New playlist' in cards.inner_text() and 'Description <literal>' in cards.inner_text();tested.add('playlists.create');cases+=1
            cards.locator(f'[data-qh-playlist-edit="{P}"]').click();assert name.input_value()=='Original';name.fill('Renamed');desc.fill('Revised');page.locator(manifest['playlists.update']['element']).click();page.wait_for_function('qhPlaylistEditor===null&&!qhPlaylistWrite');assert page.evaluate('writes[1]')==['PUT','/api/v1/playlists/'+P,{'name':'Renamed','description':'Revised'}];assert 'Renamed' in cards.inner_text();tested.add('playlists.update');cases+=1
            # Concurrent metadata change before update: no write; reject ambiguous operation and retain form.
            cards.locator(f'[data-qh-playlist-edit="{P}"]').click();name.fill('Stale');page.evaluate("disk[0].name='Concurrent'");page.locator(manifest['playlists.update']['element']).click();page.wait_for_function('!qhPlaylistWrite&&qhPlaylistEditor?.submitted');assert page.evaluate('writes.length')==2 and page.locator('#qh-playlist-update-submit').is_disabled();assert page.locator('#qh-playlist-cancel').is_enabled();page.locator('#qh-playlist-cancel').click();cases+=1
            # Smart provenance is immutable in the form; cancel with Escape, preserving focus.
            page.evaluate("disk[0].description='Smart playlist: favorites';loadPlaylists()")
            cards.locator(f'[data-qh-playlist-edit="{P}"]').click();assert desc.get_attribute('readonly') is not None;name.press('Escape');assert not form.is_visible();cases+=1
            # A creation receipt without readback cannot close the form or dispatch a duplicate.
            page.evaluate("mode='uncertain';disk=disk.filter(x=>x.id!==D)");page.locator('#qh-playlist-new').click();name.fill('Unconfirmed');page.locator(manifest['playlists.create']['element']).click();page.wait_for_function('!qhPlaylistWrite&&qhPlaylistEditor?.submitted');assert page.locator('#qh-playlist-create-submit').is_disabled();assert 'could not be confirmed' in page.locator('#qh-playlist-editor-result').inner_text();page.evaluate("qhSubmitPlaylistEditor({preventDefault(){}})");assert page.evaluate('writes.length')==3;page.locator('#qh-playlist-cancel').click();cases+=1
            # Read-only edit field, label and status remain meaningful after locale refresh.
            page.locator('#qh-playlist-new').click();assert page.locator('#qh-playlist-editor-title').inner_text()==CATALOG['qh.playlist.new_empty'];assert page.evaluate("document.querySelector('#qh-playlist-editor').scrollWidth<=document.querySelector('#qh-playlist-editor').clientWidth+1");page.locator('#qh-playlist-cancel').click()
            # Result semantic class maps to computed palette color, not a literal inline style.
            page.evaluate("qhResultMarkup($('#qh-playlist-editor-result'),'check','green','toast.created')");assert page.evaluate("getComputedStyle($('#qh-playlist-editor-result .qh-result-tone')).color===getComputedStyle(document.documentElement).getPropertyValue('--green').trim()") or page.evaluate("()=>{let e=$('#qh-playlist-editor-result .qh-result-tone'),b=document.createElement('span');b.style.color='var(--green)';e.append(b);let ok=getComputedStyle(e).color===getComputedStyle(b).color;b.remove();return ok}");cases+=1
            page.evaluate("fixtureSection('broadcast');loadSources()")
            click('broadcast.play_source',['broadcast.play_source',A]);click('broadcast.source_delete',['broadcast.source_delete',A,'Radio']);page.evaluate("showEpisodes(B,'Podcast')");click('broadcast.play_episode',['broadcast.play_episode',D,2345]);
            page.evaluate("fixtureSection('michilink');loadEcosystemDevices()")
            # Compatibility device list can be inside a disclosure, but real control is present.
            loc=page.locator(manifest['michilink.device_revoke']['element']).first;assert loc.count()==1;loc.evaluate('e=>e.click()');assert page.evaluate('calls.at(-1)')==['michilink.device_revoke',D,'Device'];tested.add('michilink.device_revoke')
            page.evaluate("fixtureSection('settings');switchSettingsTab('devices');qhDiscoveryCards($('#discover-result'),[],qhDeviceContext(),'active');loadRoomGroups()")
            click('receivers.discover',['receivers.discover',False]);page.evaluate("qhDiscoveryCards($('#discover-result'),[{receiver_id:'r1',michi_id:'m1',name:'New receiver',paired:false,authenticated:false,revoked:false,presence:'verified_online',qualification:'qualified'},{receiver_id:'r2',michi_id:'m2',name:'Trusted receiver',paired:true,authenticated:true,revoked:false,presence:'verified_online',qualification:'qualified'}],qhDeviceContext(),'active')")
            click('receivers.auth',['receivers.auth','r1']);click('home.revoke',['home.revoke','m2']);click('rooms.activate',['rooms.activate',A]);click('rooms.deactivate',['rooms.deactivate',B]);click('rooms.delete',['rooms.delete',A,'Room A']);assert page.locator(manifest['rooms.activate']['element']).count()==1
            page.evaluate("fixtureSection('chains');_currentChainId=P;$('#chain-detail').classList.remove('hidden');renderChainLinks([{id:D,chain_id:P,receiver_id:'r1',receiver_name:'Receiver',volume:50}])")
            click('chains.remove_link',['chains.remove_link',D,P]);page.evaluate("fixtureSection('settings');switchSettingsTab('advanced');renderSyncPeers(['https://node.local'])");click('sync.peer_remove',['sync.peer_remove','https://node.local']);page.evaluate("switchSettingsTab('advanced');loadJobs()")
            click('jobs.cancel',['jobs.cancel','job-1']);assert page.locator(manifest['jobs.cancel']['element']).count()==1
            # Session loss fences an outstanding create response and wipes editor fields.
            page.evaluate("fixtureSection('playlists');switchPlaylistTab('browse');mode='defer'");page.locator('#qh-playlist-new').click();name.fill('Private name');page.locator(manifest['playlists.create']['element']).click();page.wait_for_function('!!deferred');page.evaluate("AuthSession.state='anonymous';teardownProtected();AuthSession.state='authenticated';deferred()")
            page.wait_for_function('!qhPlaylistWrite');assert name.input_value()=='' and not form.is_visible() and page.evaluate('qhPlaylistEditor===null');cases+=1
            assert tested==set(IDS),(tested,set(IDS)-tested);assert static|tested==set(manifest);assert not errors,errors
            count+=len(tested);print(f'PASS {width} {theme}: {len(tested)} real selector bindings; {len(static|tested)}/{len(manifest)} selectors resolved; playlist contract and stale-state checks',flush=True);page.close()
        browser.close()
    print(f'PASS {count} selector dispatch scenarios + {cases} editor/presentation cases; simulated transport')
if __name__=='__main__':main()
