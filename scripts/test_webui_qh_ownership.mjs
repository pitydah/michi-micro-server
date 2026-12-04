import {readFileSync} from 'node:fs';
import {test} from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
const src=readFileSync(new URL('../crates/michi-api/static/app.js',import.meta.url),'utf8');
function cut(a,b){const i=src.indexOf(a),j=src.indexOf(b,i+a.length);assert.ok(i>=0&&j>i,`${a} / ${b}`);return src.slice(i,j);}
function one(a){const i=src.indexOf(a),j=src.indexOf('\n',i);assert.ok(i>=0&&j>i,a);return src.slice(i,j)+'\n';}
function deferred(){let resolve,reject;const promise=new Promise((r,j)=>{resolve=r;reject=j;});return {promise,resolve,reject};}
test('library projection changes only matching playlist, preserves other metadata and navigation',()=>{
  let renders=0,returns=0;const c=vm.createContext({qhRenderLibrary:x=>{assert.equal(x,false);renders++;},qhReturnCatalog:()=>returns++});
  vm.runInContext("let qhLibraryView={kind:'playlist',id:'p',name:'old',state:'ready',extra:42};"+cut('function qhRenameLibraryPlaylist(','function qhLibraryRows('),c);
  assert.equal(c.qhRenameLibraryPlaylist('other','new'),false);assert.equal(c.qhRemoveLibraryPlaylist('other'),false);
  assert.equal(c.qhRenameLibraryPlaylist('p','new'),true);assert.equal(vm.runInContext('qhLibraryView.name',c),'new');assert.equal(vm.runInContext('qhLibraryView.extra',c),42);
  assert.equal(c.qhRemoveLibraryPlaylist('p'),true);vm.runInContext("qhLibraryView={kind:'search',state:'ready',id:'p'}",c);
  assert.equal(c.qhRenameLibraryPlaylist('p','bad'),false);assert.equal(c.qhRemoveLibraryPlaylist('p'),false);assert.equal(renders,1);assert.equal(returns,1);
});
test('playlist owner reset invalidates pending list response even before epoch changes',async()=>{
  const d=deferred();let published=0;const c=vm.createContext({AuthSession:{state:'authenticated'},qhLibraryEpoch:1,MichiAPI:{playlists:()=>d.promise},$:()=>null,renderEmpty(){},fluentIcon(){},t:k=>k,qhValidTrackId:()=>true,renderPlaylists(){published++;},renderSmartList(){published++;}});
  vm.runInContext(cut('let qhPlaylistsRead=','function qhRenderPlaylistCards(')+one('let qhPlaylistEditor=')+cut('function qhResetPlaylistEditor(','function qhOpenPlaylistEditor(')+one('function qhResetPlaylistSession('),c);
  const p=c.loadPlaylists();c.qhResetPlaylistSession();d.resolve({playlists:[{id:'p'}]});await p;assert.equal(published,0);assert.equal(vm.runInContext('qhPlaylistWrite',c),null);
  c.MichiAPI.playlists=async()=>({playlists:[{id:'p'}]});await c.loadPlaylists();assert.equal(published,2);
});
test('audio stop delegates broadcast invalidation; late success and error do not publish',async()=>{
  const d=deferred();const messages=[];let publications=0;const audio={src:'',play:()=>d.promise,pause(){},removeAttribute(){},load(){},isConnected:false};
  const c=vm.createContext({AuthSession:{state:'authenticated'},qhLibraryEpoch:1,canPerformProtectedAction:()=>true,qhValidTrackId:()=>true,qhStartBrowserSource(){},getAudio:()=>audio,State:{audio,currentTrack:null},BrowserPlayback:{resetScrobbleState(){}},clearTimeout(){},_podcastProgressDebounce:null,showToast:(...x)=>messages.push(x),t:k=>k,qhSyntheticTracks:new WeakMap(),updateNowPlaying(){publications++;},updateMiniPlayer(){},updatePlaybackControlsUI(){},updatePlayButtons(){}});
  vm.runInContext(one('const QH_AUDIO_EVENTS=')+cut('function qhStopBrowserAudio(','function qhStartBrowserSource(')+cut('let qhBroadcastPlayRead=','async function showEpisodes(')+cut('function qhSetBroadcastTrack(','function qhTrackTitle('),c);
  const p=c.playSource('p');c.qhStopBrowserAudio();d.resolve();await p;assert.equal(publications,0);assert.equal(c.State.currentTrack,null);
  const d2=deferred();audio.play=()=>d2.promise;c.State.audio=audio;const p2=c.playSource('p');c.qhStopBrowserAudio();d2.reject(Error('late'));await p2;assert.equal(messages.length,0);
  audio.play=()=>Promise.resolve();await c.playSource('new');assert.equal(publications,1);assert.equal(c.State.currentTrack.id,'new');
});
