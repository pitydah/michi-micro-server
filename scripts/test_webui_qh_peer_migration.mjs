// Test the production parser and migration plan without touching server configuration.
import {readFileSync} from 'node:fs';
import {test} from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
const js=readFileSync(new URL('../crates/michi-api/static/app.js',import.meta.url),'utf8');
const ctx=vm.createContext({URL});
vm.runInContext(js.slice(js.indexOf('function normalizePeerInput('),js.indexOf('async function addSyncPeer(')),ctx);
const plan=xs=>JSON.parse(JSON.stringify(ctx.qhPeerMigration(xs)));
test('canonical HTTP(S) origins remain exact and editable',()=>{
  const values=['http://michi.local:19090','https://michi.local:19443','http://[::1]:9090'];
  assert.deepEqual(plan(values),{values,changed:0,invalid:0,duplicates:0,needed:false});
});
test('legacy websocket and bare origins retain the existing transport',()=>{
  const p=plan(['michi.local:19090','ws://other.local/api/sync','WSS://SAFE.local:443/api/sync','https://same.local/','http://[::1]:9090/']);
  assert.deepEqual(p.values,['http://michi.local:19090','http://other.local','https://safe.local','https://same.local','http://[::1]:9090']);assert.equal(p.changed,5);assert.equal(p.invalid,0);
});
test('duplicates are semantic, but different schemes and ports never merge',()=>{
  const p=plan(['wss://Michi.local/api/sync','https://michi.local:443','http://michi.local','https://michi.local:19443','ws://michi.local']);
  assert.deepEqual(p.values,['https://michi.local','http://michi.local','https://michi.local:19443']);assert.equal(p.duplicates,2);
});
test('malformed values including secrets are excluded, not corrected',()=>{
  const bad=['https://alice:secret@host','http://host?secret=1','http://host/#token','http://host/a/..','http://host\\evil','http://host:0','http:///host','http://host\u0000','http://host\u0085','ftp://host','http://host:65536','http://host/api/sync/','https://@host',''];
  assert.deepEqual(plan(bad),{values:[],changed:0,invalid:bad.length,duplicates:0,needed:true});
});
test('new entries retain HTTP(S)-only contract',()=>{
  for(const value of ['host:9090','ws://host','wss://host'])assert.equal(ctx.normalizePeerInput(value),null);
  assert.equal(ctx.normalizePeerInput('https://host/api/sync'),'https://host');
});
test('migration is idempotent and preserves order of first valid origin',()=>{
  const p=plan(['wss://b.local','http://a.local','https://b.local/','http://a.local:80']);assert.deepEqual(p.values,['https://b.local','http://a.local']);assert.equal(plan(p.values).needed,false);
});
