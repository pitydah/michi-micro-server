import test from 'node:test';
import assert from 'node:assert/strict';
import vm from 'node:vm';
import {readFileSync} from 'node:fs';
const source=readFileSync(new URL('../crates/michi-api/static/app.js',import.meta.url),'utf8');
const cut=(a,b)=>{const i=source.indexOf(a),j=source.indexOf(b,i+a.length);assert.ok(i>=0&&j>i);return source.slice(i,j);};
const auth=cut('function openAuthModal()', 'let qhDetailTrackId');
const locales=['en','es','pt','de','fr','it','ru','zh','ja'];
// Validate the exact newly introduced namespace independent of legacy locale entries.
const maps=locales.map(locale=>{
 const src=readFileSync(new URL(`../crates/michi-api/static/i18n/${locale}.json`,import.meta.url),'utf8');
 const entries=[...src.matchAll(/^\s*"(qh\.ui\.[^"]+)"\s*:\s*("(?:[^"\\]|\\.)*")\s*,?\s*$/gm)].map(m=>[m[1],JSON.parse(m[2])]);
 assert.equal(entries.length,new Set(entries.map(x=>x[0])).size,locale+' duplicate keys');return Object.fromEntries(entries);
});
const keys=Object.keys(maps[0]).sort();
for(const [idx,locale] of locales.entries())test('locale namespace '+locale,()=>{
 const dict=maps[idx];assert.deepEqual(Object.keys(dict).sort(),keys);assert.ok(keys.length>=58);
 for(const key of keys){assert.ok(dict[key].trim());assert.deepEqual([...dict[key].matchAll(/\{\w+\}/g)].map(m=>m[0]).sort(),[...maps[0][key].matchAll(/\{\w+\}/g)].map(m=>m[0]).sort(),key);}
});
function fixture(){
 const nodes=new Map();const calls=[];const node=(id)=>{if(!nodes.has(id))nodes.set(id,{value:'',textContent:'',style:{},classList:{add(){calls.push('closed')},remove(){},toggle(){}},setAttribute(k,v){this[k]=v;}});return nodes.get(id)};
 const c=vm.createContext({$:node,t:k=>maps[1][k]||k,AuthSession:{state:'anonymous',render(){},async check(){calls.push('check');}},MichiAPI:{async login(u,p){calls.push(['login',u,p])},async register(u,p){calls.push(['register',u,p])}},bootstrapPublic:async()=>calls.push('public'),bootstrapProtected:async()=>calls.push('protected'),showToast:(...x)=>calls.push(x),teardownProtected(){}});
 vm.runInContext(cut('const qhLocaleBindings','function applyI18n()')+auth,c);return {c,node,calls};
}
test('auth requires both credentials and uses active locale',async()=>{const f=fixture();await f.c.submitAuth();assert.equal(f.node('#auth-error-msg').textContent,maps[1]['qh.ui.credentials_required']);assert.deepEqual(f.calls,[])});
test('auth success only after confirmed session',async()=>{const f=fixture();f.node('#auth-username').value='user';f.node('#auth-password').value='example';await f.c.submitAuth();assert.deepEqual(f.calls,[['login','user','example'],'check']);assert.equal(f.node('#auth-error-msg').textContent,maps[1]['qh.ui.sign_in_error']);});
test('confirmed auth clears password and bootstraps protected view',async()=>{const f=fixture();f.node('#auth-username').value='user';f.node('#auth-password').value='example';f.c.AuthSession.check=async()=>{f.calls.push('check');f.c.AuthSession.state='authenticated'};await f.c.submitAuth();assert.deepEqual(f.calls,[['login','user','example'],'check','closed','public','protected']);assert.equal(f.node('#auth-password').value,'');});
test('raw server errors are not copied into auth UI',async()=>{const f=fixture();f.node('#auth-username').value='user';f.node('#auth-password').value='example';f.c.MichiAPI.login=async()=>{throw Error('private backend string')};await f.c.submitAuth();assert.equal(f.node('#auth-error-msg').textContent,maps[1]['qh.ui.sign_in_error']);assert.equal(f.calls.length,0);});
test('auth tab communicates selection with text and aria-pressed',()=>{const f=fixture();f.c.switchAuthTab('register');assert.equal(f.node('#auth-tab-register')['aria-pressed'],'true');assert.equal(f.node('#auth-tab-login')['aria-pressed'],'false');assert.equal(f.node('#auth-submit-btn').textContent,maps[1]['qh.ui.register']);});
const css=readFileSync(new URL('../crates/michi-api/static/styles.css',import.meta.url),'utf8').split('/* WUI-K10-DEV03')[1];
const tokens=block=>Object.fromEntries([...block.matchAll(/--qh-([\w-]+):\s*(#[\da-fA-F]{6})\b/g)].map(m=>[m[1],m[2]]));
const dark=tokens(css.match(/:root\s*\{([^}]+)\}/)[1]);
const light={...dark,...tokens(css.match(/\[data-theme="light"\]\s*\{([^}]+)\}/)[1])};
function luminance(hex){const values=[1,3,5].map(i=>parseInt(hex.slice(i,i+2),16)/255).map(v=>v<=.04045?v/12.92:((v+.055)/1.055)**2.4);return values[0]*.2126+values[1]*.7152+values[2]*.0722;}
for(const [name,palette] of Object.entries({dark,light}))test('canonical token contrast '+name,()=>{
 const pairs=['text','muted','accent','success','warning','danger'].flatMap(f=>['canvas','surface','raised'].map(b=>[f,b,4.5]));pairs.push(['on-accent','accent',4.5],['control-border','surface',3],['control-border','canvas',3]);
 for(const [f,b,min] of pairs){const [x,y]=[luminance(palette[f]),luminance(palette[b])].sort((a,b)=>a-b);assert.ok((y+.05)/(x+.05)>=min,`${name} ${f}/${b}`);}
});
