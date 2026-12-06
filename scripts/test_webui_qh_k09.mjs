// Runs against the real patched WebUI source, with isolated API/DOM fixtures.
// node --test scripts/test_webui_qh_k09.mjs
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
const source = readFileSync(new URL('../crates/michi-api/static/app.js', import.meta.url), 'utf8');
const html = readFileSync(new URL('../crates/michi-api/static/index.html', import.meta.url), 'utf8');
const english=JSON.parse(readFileSync(new URL('../crates/michi-api/static/i18n/en.json', import.meta.url),'utf8'));
const translate=(key,vars={})=>(english[key]||key).replace(/\{(\w+)\}/g,(token,k)=>Object.hasOwn(vars,k)?String(vars[k]):token);
const slice = (start, end) => {
  const a = source.indexOf(start), b = source.indexOf(end, a + start.length);
  assert.ok(a >= 0 && b > a, `missing source boundaries: ${start}`);
  return source.slice(a, b);
};
const integrity = slice('function classifyIntegrityResult(', '// ── Chains');
const clean = {status:'ok', quick_check:'ok', foreign_key_violations:0, integrity_verified:true};
const invalid = [null, {}, {status:'ok', missing:0}, {...clean, integrity_verified:false}, {...clean, foreign_key_violations:1}, {...clean, foreign_key_violations:-1}, {...clean, foreign_key_violations:'0'}, {...clean, quick_check:'bad'}, {...clean, status:'corrupt'}, {...clean, foreign_key_violations:0.5}];
function makeElement() {return {textContent:'', className:'', disabled:false, children:[], attrs:{}, classList:{add(){}},setAttribute(k,v){this.attrs[k]=v},append(...nodes){this.children=nodes}}}
function fixture(api={}) {
  const result=makeElement(), btn=makeElement();
  const ctx=vm.createContext({AuthSession:{state:'authenticated'}, canPerformProtectedAction:()=>true, MichiAPI:api,
    $:id=>id==='#integrity-result'?result:id==='#verify-integrity-btn'?btn:null,
    document:{createElement:makeElement}, t:(key,vars)=>key+(vars?':'+vars.count:'')});
  vm.runInContext(integrity,ctx);return {ctx,result,btn};
}
test('database verification: all four contract fields must agree',()=>{
  const {ctx}=fixture();assert.equal(ctx.classifyIntegrityResult(clean).state,'ok');
  assert.equal(ctx.classifyIntegrityResult({status:'corrupt',quick_check:'ok',foreign_key_violations:2,integrity_verified:false}).state,'corrupt');
  assert.equal(ctx.classifyIntegrityResult({status:'corrupt',quick_check:'damaged',foreign_key_violations:0,integrity_verified:false}).state,'corrupt');
  for(const value of invalid) assert.equal(ctx.classifyIntegrityResult(value).state,'unknown');
});
test('database verification prevents duplicate requests and ignores result after teardown',async()=>{
  let count=0,finish;const {ctx,btn}=fixture({backupVerify:()=>{count++;return new Promise(r=>finish=r)}});
  const pending=ctx.verifyIntegrity();await ctx.verifyIntegrity();assert.equal(count,1);assert.equal(btn.disabled,true);
  ctx.resetIntegrityResult();ctx.AuthSession.state='anonymous';finish(clean);await pending;
  assert.equal(ctx._integrityResult,null);assert.equal(btn.disabled,false);
});
test('database network error never renders raw backend message',async()=>{
  const {ctx,result,btn}=fixture({backupVerify:async()=>{throw Error('secret backend details')}});
  await ctx.verifyIntegrity();assert.equal(ctx._integrityResult.state,'error');assert.equal(btn.disabled,false);
  assert.equal(result.children[1].textContent,'qh.integrity.error');
});
test('database UI exposes a named live result and no false file check',()=>{
  assert.match(html,/id="verify-integrity-btn"[^>]*data-i18n="qh.integrity.action"/);
  assert.match(html,/id="integrity-result"[^>]*role="status"/);
  assert.doesNotMatch(integrity,/resp\.(missing|available|total)\b/);
  assert.doesNotMatch(html,/File Availability Check|Check Files/);
});
const volume = slice('// ── Chains ──', '// ── Keyboard shortcuts');
function volumeFixture() {
  const sent=[], jobs=new Map();let next=0;
  const ctx=vm.createContext({currentSection:'chains',AuthSession:{state:'authenticated'},qhLibraryEpoch:0,qhValidTrackId:()=>false,canPerformProtectedAction:()=>true,qhLinkCurrent:()=>ctx.AuthSession.state==='authenticated',
    $:()=>({textContent:''}),showToast(){},t:k=>k,setTimeout:fn=>{jobs.set(++next,fn);return next},clearTimeout:id=>jobs.delete(id)});
  vm.runInContext(slice('const qhLocaleBindings','function applyI18n()')+volume,ctx);ctx._currentChainId='A';vm.runInContext('qhChainSnapshot={chain:{id:"A"}}',ctx);
  ctx.qhChainWrite=async (id,op)=>{ctx.MichiAPI={setChainVolume:async(_id,n)=>{sent.push([id,n]);return {}},chain:async()=>({})};await op({links:[{}]},()=>true);};
  return {ctx,sent,jobs,flush:async()=>{const batch=[...jobs.values()];jobs.clear();for(const fn of batch)await fn()}};
}
test('volume changes are scoped to the selected output and stale callback is rejected',async()=>{
  const f=volumeFixture();f.ctx.setChainVolume('30');f.ctx._currentChainId='B';await f.flush();assert.equal(f.sent.length,0);
  f.ctx.setChainVolume('45');await f.flush();assert.deepEqual(f.sent,[['B',45]]);
});
test('volume debounce sends latest value only; logout and invalid values send nothing',async()=>{
  const f=volumeFixture();f.ctx.setChainVolume('30');f.ctx.setChainVolume('40');await f.flush();assert.deepEqual(f.sent,[['A',40]]);
  for(const val of ['-1','101','0.1','garbage','']) f.ctx.setChainVolume(val);
  await f.flush();assert.equal(f.sent.length,1);
  f.ctx.setChainVolume('50');f.ctx.cancelChainVolume();f.ctx.AuthSession.state='anonymous';await f.flush();assert.equal(f.sent.length,1);
});
test('smart playlist rejects invalid year or count without silently changing it',async()=>{
  const fields={'#smart-name':{value:'List'},'#smart-rule':{value:'by_year'},'#smart-param':{value:'not a year'},'#smart-limit':{value:'50'}};
  const calls=[];const ctx=vm.createContext({$:(id)=>fields[id],canPerformProtectedAction:()=>true,t:x=>x,showToast(){},MichiAPI:{smartPlaylist:async(...args)=>calls.push(args)},loadPlaylists(){},switchPlaylistTab(){}});
  Object.assign(ctx,{qhLibraryEpoch:0,AuthSession:{state:'authenticated'},qhValidTrackId:()=>true,qhTracksValid:()=>true});vm.runInContext(slice('let qhSmartBusy=', '// ── History'),ctx);
  await ctx.createSmartPlaylist();assert.equal(calls.length,0);
  fields['#smart-param'].value='1998';fields['#smart-limit'].value='1.5';await ctx.createSmartPlaylist();assert.equal(calls.length,0);
  fields['#smart-limit'].value='50';await ctx.createSmartPlaylist();assert.equal(calls.length,1);assert.equal(calls[0][2].year,1998);assert.equal(calls[0][2].limit,50);
});
test('handoff requires explicit numeric position and real boolean/position evidence',async()=>{
  const result={innerHTML:''},fields={'#handoff-track-id':{value:'song'},'#handoff-position':{value:'oops'},'#handoff-playing':{checked:false},'#handoff-result':result,'#handoff-current-state':{textContent:''}};
  const calls=[];let reply={track_id:'song'};const ctx=vm.createContext({$:(id)=>fields[id],canPerformProtectedAction:()=>true,showToast(){},fluentIcon:x=>x,esc:String,t:x=>x,qhLibraryEpoch:0,qhOutputBusy:false,qhLinkCurrent:()=>true,qhValidTrackId:id=>id==='song',setTimeout:fn=>{fn();return 1},MichiAPI:{handoff:async body=>{calls.push(body);return {status:"handoff_accepted",track_id:body.track_id,playing:body.playing,position_ms:body.position_ms}},playbackState:async()=>reply}});
  vm.runInContext(slice('const qhLocaleBindings','function applyI18n()')+slice('let qhHandoffBusy=', 'function startDevicePolling()'),ctx);
  await ctx.transferHandoff();assert.equal(calls.length,0);
  fields['#handoff-position'].value='0';await ctx.transferHandoff();assert.equal(calls.length,1);assert.doesNotMatch(result.innerHTML,/\bqh-result-tone--green\b/);
  reply={track_id:'song',playing:false,position_ms:0};await ctx.transferHandoff();assert.match(result.innerHTML,/\bqh-result-tone--green\b/);
  reply={track_id:'song',playing:false,is_playing:true,position_ms:0};await ctx.transferHandoff();assert.doesNotMatch(result.innerHTML,/\bqh-result-tone--green\b/);
});
test('peer address is not cleared on failed persistence',async()=>{
  const input={value:'https://server.example'};let ok=false;
  const ctx=vm.createContext({$:(id)=>id==='#settings-new-peer'?input:null,canPerformProtectedAction:()=>true,_currentPeers:[],qhLibraryEpoch:0,qhLinkCurrent:epoch=>epoch===0,showToast(){},URL,t:x=>x,saveSetting:async()=>ok});
  vm.runInContext(slice('function normalizePeerInput(', 'async function removeSyncPeer('),ctx);
  await ctx.addSyncPeer();assert.equal(input.value,'https://server.example');ok=true;await ctx.addSyncPeer();assert.equal(input.value,'');
});
const settingsState = slice('const QH_SETTING_CONTROLS', 'async function loadSettings(');
const writeState = slice('async function saveSetting(', 'var _currentPeers');
function settingsFixture() {
  const sent=[]; const snapshot={active:{job_max_concurrent:2,max_remote_bitrate:123456,remote_sync:false},configured:{job_max_concurrent:4,max_remote_bitrate:123456,remote_sync:false,theme:'dark'},theme:'dark',pending_restart_fields:['job_max_concurrent'],effective_sources:{remote_sync:'environment'},env_overrides:['remote_sync']};
  const ctx=vm.createContext({AuthSession:{state:'authenticated'},qhServicesBusy:null,qhRenderServices(){},qhCancelLocaleRead(){},canPerformProtectedAction:()=>true,$:()=>null,renderRestartBanner(){},showToast(){},t:x=>x,MichiAPI:{updateSettings:async body=>{sent.push(body);return {status:'settings_updated'}}},loadSettings:async()=>true});
  vm.runInContext(settingsState+writeState,ctx);ctx.snapshot=snapshot;vm.runInContext('qhSettings = snapshot',ctx);return {ctx,sent,snapshot};
}
test('17 known settings; configured and active values distinct; environment lock and unknown',()=>{
  const {ctx,snapshot}=settingsFixture();assert.equal(vm.runInContext('Object.keys(QH_SETTING_CONTROLS).length',ctx),17);
  const x=ctx.qhSettingState(snapshot,'job_max_concurrent');assert.equal(x.active,2);assert.equal(x.saved,4);assert.equal(x.pending,true);
  assert.equal(ctx.qhSettingState(snapshot,'remote_sync').locked,true);assert.equal(ctx.qhSettingState({},'remote_sync').known,false);
  assert.equal(ctx.qhSettingState(snapshot,'max_remote_bitrate').known,true);assert.equal(ctx.qhSettingState(snapshot,'theme').preference,true);
  assert.equal(ctx.qhValidSetting('backup_max_keep',1.5),false);assert.equal(ctx.qhValidSetting('job_max_concurrent',33),false);
});
test('write confirmation depends on persisted readback, not the PUT success alone',async()=>{
  const {ctx,snapshot,sent}=settingsFixture();assert.equal(await ctx.saveSetting('remote_sync',true),false);assert.equal(sent.length,0);
  assert.equal(await ctx.saveSetting('job_max_concurrent',6),false);assert.equal(vm.runInContext('qhSettingsDraft.value',ctx),6);
  snapshot.configured.job_max_concurrent=6;assert.equal(await ctx.saveSetting('job_max_concurrent',6),true);assert.equal(sent.length,1);assert.equal(vm.runInContext('qhSettingsDraft',ctx),null);
});
test('single-flight save; logout invalidates completion',async()=>{
  const {ctx,sent}=settingsFixture();let resolve;ctx.MichiAPI.updateSettings=body=>{sent.push(body);return new Promise(r=>resolve=r)};
  const p=ctx.saveSetting('job_max_concurrent',6);assert.equal(await ctx.saveSetting('job_max_concurrent',7),false);assert.equal(sent.length,1);
  ctx.resetQhSettings();ctx.AuthSession.state='anonymous';resolve({status:'settings_updated'});assert.equal(await p,false);assert.equal(vm.runInContext('qhSettingsDraft',ctx),null);
});
test('network failure retains draft and does not report success',async()=>{
  const {ctx}=settingsFixture();ctx.MichiAPI.updateSettings=async()=>{throw Error('secret')};
  assert.equal(await ctx.saveSetting('job_max_concurrent',6),false);assert.equal(vm.runInContext('qhSettingsDraft.error',ctx),true);
  assert.equal(vm.runInContext('qhSettingsDraft.value',ctx),6);
});
test('peer input normalizes origins and rejects credentials and ambiguous paths',()=>{
  const ctx=vm.createContext({URL});vm.runInContext(slice('function normalizePeerInput(', 'async function addSyncPeer('),ctx);
  assert.equal(ctx.normalizePeerInput('https://SERVER.example:443/'),'https://server.example');
  assert.equal(ctx.normalizePeerInput('http://[::1]:9090/'),'http://[::1]:9090');
  assert.equal(ctx.normalizePeerInput('https://server.example/api/sync'),'https://server.example');
  for(const invalid of ['http://host:0','http://host/a/..','https://@host','http:///api/sync'])assert.equal(ctx.normalizePeerInput(invalid),null);
  for(const bad of ['ftp://host','http://u:p@host','http://host/path','http://host?q=1','http://host/#x','http://host\\x','http://host:99999','host:9090'])assert.equal(ctx.normalizePeerInput(bad),null,bad);
});
test('home trust needs explicit ready evidence, never merely a public key',()=>{
  const ctx=vm.createContext({});vm.runInContext(slice('let qhTrustGeneration', 'window.loadHomeTrustInfo'),ctx);
  const ids={home_id:'id',root_authority_public_key:'public'};
  for(const state of [undefined,'unknown','unexpected'])assert.equal(ctx.classifyHomeTrust({...ids,trust_state:state}),'unknown');
  assert.equal(ctx.classifyHomeTrust({...ids,trust_state:'ready'}),'ready');assert.equal(ctx.classifyHomeTrust({trust_state:'ready'}),'unknown');
  assert.equal(ctx.classifyHomeTrust({...ids,trust_state:'recovery_required'}),'recovery');assert.equal(ctx.classifyHomeTrust({...ids,trust_state:'degraded'}),'degraded');
});
test('sync peer mutation aborts when fresh settings list differs from the displayed list',async()=>{
  const {ctx,snapshot,sent}=settingsFixture();snapshot.active.sync_peers=['http://old'];snapshot.configured.sync_peers=['http://old'];snapshot.sync_peers_revision='a'.repeat(64);
  ctx.loadSettings=async()=>{snapshot.configured.sync_peers=['http://other'];return true};
  assert.equal(await ctx.saveSetting('sync_peers',['http://old','https://new']),false);assert.equal(sent.length,0);
  assert.equal(await ctx.saveSetting('sync_peers',['http://old','https://new']),false);assert.equal(sent.length,0);
});
test('watcher state never becomes operational based only on scan module enabled',()=>{
  const ctx=vm.createContext({});vm.runInContext(slice('function classifyWatcherStatus(', 'async function loadSettings('),ctx);
  assert.equal(ctx.classifyWatcherStatus({modules:[{name:'scan',enabled:true}]}),'enabled_unverified');
  assert.equal(ctx.classifyWatcherStatus({modules:[{name:'scan',enabled:false}]}),'disabled');
  for(const value of [null,{}, {modules:{}},{modules:[{name:'scan',enabled:'true'}]}])assert.equal(ctx.classifyWatcherStatus(value),'unknown');
});
const listId='33333333-3333-4333-8333-333333333333',trackA='11111111-1111-4111-8111-111111111111',trackB='22222222-2222-4222-8222-222222222222';
function playlistFixture() {
  const fields={'#sync-playlist-name':{value:'Local'},'#sync-playlist-tracks':{value:trackA+'\n'+trackB},'#sync-playlist-result':{innerHTML:'',textContent:''},'#qh-local-playlist-create':{disabled:false}};
  const calls=[],ctx=vm.createContext({$:id=>fields[id],AuthSession:{state:'authenticated'},canPerformProtectedAction:()=>true,showToast(){},t:translate,fluentIcon:x=>x,esc:String,loadPlaylists(){},MichiAPI:{createPlaylist:async()=>{calls.push('create');return {playlist:{id:listId}}},addPlaylistTrack:async(id,track)=>{calls.push([id,track]);if(track===trackB)throw Error('fail');return {status:'ok',playlist_track:{track_id:track}};}}});
  vm.runInContext(slice('const qhLocaleBindings','function applyI18n()')+slice('let qhLocalPlaylistGeneration', 'async function transferHandoff('),ctx);return {ctx,fields,calls};
}
test('local playlist reports partial creation honestly, prevents silent duplicate retry',async()=>{
  const {ctx,fields,calls}=playlistFixture();await ctx.syncPlaylist();assert.deepEqual(calls,['create',[listId,trackA],[listId,trackB]]);
  assert.match(fields['#sync-playlist-result'].innerHTML,/Playlist created with some tracks not confirmed/);assert.equal(fields['#sync-playlist-name'].value,'');
  await ctx.syncPlaylist();assert.equal(calls.length,3);
});
test('local playlist suppresses duplicated in-flight create and stops stale completion after logout',async()=>{
  const {ctx,fields,calls}=playlistFixture();let finish;ctx.MichiAPI.createPlaylist=()=>{calls.push('create');return new Promise(r=>finish=r)};
  const job=ctx.syncPlaylist();await ctx.syncPlaylist();assert.equal(calls.length,1);ctx.resetLocalPlaylistCreation();ctx.AuthSession.state='anonymous';finish({playlist:{id:listId}});await job;
  assert.equal(calls.length,1);assert.equal(fields['#sync-playlist-name'].value,'');assert.equal(fields['#qh-local-playlist-create'].disabled,false);
});
test('playlist rejects invalid path IDs before creation, invalid returned ID before adding',async()=>{
  const {ctx,fields,calls}=playlistFixture();fields['#sync-playlist-tracks'].value='../other';await ctx.syncPlaylist();assert.equal(calls.length,0);
  fields['#sync-playlist-tracks'].value=trackA;ctx.MichiAPI.createPlaylist=async()=>{calls.push('create');return {playlist:{id:'invalid'}}};
  await ctx.syncPlaylist();assert.deepEqual(calls,['create']);assert.match(fields['#sync-playlist-result'].textContent,/could not be confirmed/);
});
test('playlist addition requires status ok and playlist_track, not merely HTTP completion',async()=>{
  const {ctx,fields,calls}=playlistFixture();ctx.MichiAPI.addPlaylistTrack=async(id,track)=>{calls.push([id,track]);return {status:'ok'}};
  await ctx.syncPlaylist();assert.equal(calls.length,3);assert.match(fields['#sync-playlist-result'].innerHTML,/no requested tracks added/);assert.doesNotMatch(fields['#sync-playlist-result'].innerHTML,/\bqh-result-tone--green\b/);
});

test('Quiet Hi-Fi player presentation follows section, width and manual choice',()=>{
  const ctx=vm.createContext({});
  vm.runInContext(slice('const QH_MUSICAL_SECTIONS =','function qhRenderShell()'),ctx);
  for(const section of ['dashboard','library','playlists','broadcast','history']) {
    assert.equal(ctx.qhPlayerMode(section,true,true,null),'expanded');
    assert.equal(ctx.qhPlayerMode(section,true,false,null),'compact');
    assert.equal(ctx.qhPlayerMode(section,false,true,null),'compact');
  }
  for(const section of ['settings','scan','status','michilink','chains']) {
    assert.equal(ctx.qhPlayerMode(section,true,true,null),'compact');
    assert.equal(ctx.qhPlayerMode(section,true,true,true),'expanded');
    assert.equal(ctx.qhPlayerMode(section,false,true,true),'detail');
  }
  assert.equal(ctx.qhPlayerMode('library',true,true,false),'compact');
});
test('Quiet Hi-Fi preserves the ten destinations and only the two existing player presentations',()=>{
  const destinations=[...html.matchAll(/data-section="([a-z]+)"/g)].map(m=>m[1]);
  assert.deepEqual(destinations,['dashboard','library','playlists','broadcast','scan','michilink','status','settings','history','chains']);
  assert.equal((html.match(/id="mini-player"/g)||[]).length,1);
  assert.equal((html.match(/id="qh-now-playing"/g)||[]).length,1);
  assert.match(html,/id="qh-player-expand"[^>]*aria-controls="qh-now-playing"/);
  assert.equal((html.match(/id="audio-player"/g)||[]).length,1);
});

const finderSource=slice('const QH_FIND_TABS', 'function switchSettingsTab(');
const catalog=JSON.parse(readFileSync(new URL('../crates/michi-api/static/i18n/en.json',import.meta.url),'utf8'));
test('settings index covers every persisted parameter and routes only to existing controls',()=>{
  const ctx=vm.createContext({t:key=>catalog[key]||key});vm.runInContext(finderSource,ctx);
  const items=vm.runInContext('QH_FIND_ITEMS',ctx);
  assert.equal(items.length,36);assert.equal(items.filter(x=>x.help).length,17);
  for(const item of items){assert.ok(catalog[item.title]);assert.ok(html.includes(item.selector.startsWith('#')?'id="'+item.selector.slice(1)+'"':item.selector.slice(1)));if(item.help)assert.ok(catalog[item.help]);}
  assert.ok(ctx.qhFindMatches('cópias').some(x=>x.key==='auto_backup_enabled'));
  assert.ok(ctx.qhFindMatches('FLAC').some(x=>x.key==='stream_profile'));
  assert.ok(ctx.qhFindMatches('CORS').some(x=>x.key==='dev_mode'));
  assert.equal(ctx.qhFindMatches('private-token-fixture').length,0);
  assert.equal(ctx.qhFindMatches('   ').length,0);
});
const scanSource=slice('let qhScanEpoch=', '// ── Canonical Playback');
test('scan counts require explicit valid API evidence, including zero',()=>{
  const ctx=vm.createContext({});vm.runInContext(scanSource,ctx);
  assert.equal(ctx.qhClassifyScan({status:'ok',scanned:0,saved:0}).state,'reported');
  for(const r of [null,{}, {status:'ok',scanned:2},{status:'ok',scanned:-1,saved:0},{status:'ok',scanned:1,saved:'1'},{status:'error',scanned:1,saved:1}])assert.equal(ctx.qhClassifyScan(r).state,'unknown');
});
test('shared scan blocks duplicate submission and invalidates old session result',async()=>{
  let done,calls=0,refresh=0;const ctx=vm.createContext({AuthSession:{state:'authenticated'},canPerformProtectedAction:()=>true,$$:()=>[],t:x=>x,MichiAPI:{scan:()=>{calls++;return new Promise(r=>done=r)}},loadDashboard:()=>{refresh++},loadTracks:()=>{refresh++}});vm.runInContext(scanSource,ctx);
  const request=ctx.handleScan();await ctx.handleScan();assert.equal(calls,1);ctx.qhResetScan();ctx.AuthSession.state='anonymous';done({status:'ok',scanned:1,saved:1});await request;assert.equal(refresh,0);assert.equal(vm.runInContext('qhScanResult',ctx),null);
});
test('sensitive setting writes require confirmation; cancelled or stale confirmation writes nothing',()=>{
  const {ctx,snapshot}=settingsFixture();snapshot.active.dev_mode=false;snapshot.configured.dev_mode=false;
  let callback,writes=0;ctx.showModal=(title,message,confirm,fn)=>{callback=fn};ctx.saveSetting=()=>{writes++};
  vm.runInContext(slice('function qhRequestSettingChange(', 'async function saveSetting('),ctx);
  ctx.qhRequestSettingChange('dev_mode',true);assert.equal(writes,0);callback();assert.equal(writes,1);
  ctx.qhRequestSettingChange('dev_mode',true);ctx.AuthSession.state='anonymous';callback();assert.equal(writes,1);
  ctx.AuthSession.state='authenticated';ctx.qhRequestSettingChange('dev_mode',true);snapshot.configured.dev_mode=true;callback();assert.equal(writes,1);
});
