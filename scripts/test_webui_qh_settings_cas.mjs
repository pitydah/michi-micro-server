import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import {readFileSync} from 'node:fs';
import {resolve} from 'node:path';
const src=readFileSync(process.env.MICHI_QH_BASELINE?resolve(process.env.MICHI_QH_BASELINE,'crates/michi-api/static/app.js'):new URL('../crates/michi-api/static/app.js',import.meta.url),'utf8');
function slice(a,b){const i=src.indexOf(a),j=src.indexOf(b,i+a.length);assert.ok(i>=0&&j>i);return src.slice(i,j);}
function fixture(){
 const disk={job_max_concurrent:2,backup_max_keep:5};const sent=[];let available=true,locked=false;
 const snapshot=()=>({active:{job_max_concurrent:2,backup_max_keep:5},configured:{...disk},configured_available:available,pending_restart_fields:[],effective_sources:locked?{job_max_concurrent:'environment'}:{},env_overrides:[]});
 const c=vm.createContext({AuthSession:{state:'authenticated'},qhServicesBusy:null,qhRenderServices(){},qhCancelLocaleRead(){},canPerformProtectedAction:()=>true,$:()=>null,renderRestartBanner(){},showToast(){},t:x=>x,snapshot,loadSettings:async()=>{vm.runInContext('qhSettings=snapshot()',c);return true;},MichiAPI:{updateSettings:async body=>{sent.push(body);const expected=body.expected_setting_value;if(expected&&(disk[expected.field]!==expected.value||locked))throw Error('409');for(const key of ['job_max_concurrent','backup_max_keep'])if(Object.hasOwn(body,key))disk[key]=body[key];return {status:'settings_updated'};}}});
 vm.runInContext(slice('const QH_SETTING_CONTROLS','async function loadSettings(')+slice('async function saveSetting(','var _currentPeers')+'\nqhSettings=snapshot();',c);
 return {c,disk,sent,snapshot,setAvailable:v=>available=v,setLocked:v=>locked=v};
}
test('CAS carries the observed scalar, not desired value',async()=>{const f=fixture();assert.equal(await f.c.saveSetting('job_max_concurrent',6),true);assert.equal(JSON.stringify(f.sent[0]),JSON.stringify({job_max_concurrent:6,expected_setting_value:{field:'job_max_concurrent',value:2}}));});
test('conflict never overwrites concurrent change and retains draft',async()=>{const f=fixture();f.disk.job_max_concurrent=4;assert.equal(await f.c.saveSetting('job_max_concurrent',6),false);assert.equal(f.disk.job_max_concurrent,4);assert.equal(vm.runInContext('qhSettingsDraft.error',f.c),true);assert.equal(f.sent.length,1);});
test('different field change is preserved',async()=>{const f=fixture();f.disk.backup_max_keep=8;assert.equal(await f.c.saveSetting('job_max_concurrent',6),true);assert.equal(f.disk.backup_max_keep,8);});
test('unreadable configured snapshot cannot certify or initiate write',async()=>{const f=fixture();f.setAvailable(false);await f.c.loadSettings();assert.equal(f.c.qhSettingState(f.snapshot(),'job_max_concurrent').known,false);assert.equal(await f.c.saveSetting('job_max_concurrent',6),false);assert.equal(f.sent.length,0);});
test('environment override in readback prevents applied claim',async()=>{const f=fixture();const original=f.c.MichiAPI.updateSettings;f.c.MichiAPI.updateSettings=async body=>{const result=await original(body);f.setLocked(true);return result;};assert.equal(await f.c.saveSetting('job_max_concurrent',6),false);assert.equal(vm.runInContext('qhSettingsDraft.unverified',f.c),true);});
test('lost response does not cause implicit replay; explicit same-value retry only reads',async()=>{const f=fixture();const original=f.c.MichiAPI.updateSettings;f.c.MichiAPI.updateSettings=async body=>{await original(body);throw Error('lost response');};assert.equal(await f.c.saveSetting('job_max_concurrent',6),false);assert.equal(f.sent.length,1);await f.c.loadSettings();assert.equal(await f.c.saveSetting('job_max_concurrent',6),true);assert.equal(f.sent.length,1);});
