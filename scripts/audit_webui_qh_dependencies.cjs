// K19: lexical cross-domain inventory and bounded alias/field mutation audit.
// Node 22 --expose-internals. No new runtime or npm dependency.
// Not a general JavaScript points-to analysis: calls, dynamic keys and escaped
// objects can alias arbitrarily. The report is a regression guard, not a proof.
const fs=require('node:fs'),path=require('node:path'),assert=require('node:assert/strict');
const acorn=require('internal/deps/acorn/acorn/dist/acorn');
const shared={State:{status:'05-live-status.js',serverInfo:'05-live-status.js',eventWs:'05-live-status.js',eventWsEverDisconnected:'05-live-status.js',dashboard:'06-library.js',tracks:'06-library.js',allTracks:'06-library.js',currentTrack:'07-playback.js',queue:'07-playback.js',audio:'07-playback.js',currentPodcastEpisode:'07-playback.js'},BrowserPlayback:'07-playback.js',ServerPlayback:'07-playback.js',AuthSession:'02-session-locale.js'};
const mutators=new Set(['push','pop','shift','unshift','splice','sort','reverse','fill','copyWithin','set','add','delete','clear']);
const bulk=new Set(['assign','defineProperty','defineProperties','setPrototypeOf','freeze','seal','preventExtensions']);
const funcs=new Set(['FunctionDeclaration','FunctionExpression','ArrowFunctionExpression']);
const blocks=new Set(['BlockStatement','ForStatement','ForInStatement','ForOfStatement','SwitchStatement','CatchClause','ClassDeclaration','ClassExpression','StaticBlock']);
const kids=n=>Object.entries(n).flatMap(([k,v])=>Array.isArray(v)?v.filter(x=>x&&typeof x.type==='string').map(x=>[k,x]):v&&typeof v.type==='string'?[[k,v]]:[]);
function bindingIds(n){if(!n)return [];switch(n.type){case'Identifier':return[n];case'ArrayPattern':return n.elements.flatMap(bindingIds);case'ObjectPattern':return n.properties.flatMap(p=>bindingIds(p.type==='RestElement'?p.argument:p.value));case'AssignmentPattern':return bindingIds(n.left);case'RestElement':return bindingIds(n.argument);default:return[];}}
function bindingPaths(n,keys=[]){
  if(!n)return [];
  if(n.type==='Identifier')return [[n,keys]];
  if(n.type==='ObjectPattern')return n.properties.flatMap(p=>p.type==='Property'&&!p.computed?bindingPaths(p.value,[...keys,p.key.name??String(p.key.value)]):[]);
  if(n.type==='ArrayPattern')return n.elements.flatMap((e,i)=>bindingPaths(e,[...keys,String(i)]));
  // Defaults and rest construct or may select independent values; don't assert aliases.
  return [];
}
function audit(sources){
  const scope=(parent,kind)=>({parent,kind,bindings:new Map(),receiver:kind==='function'?null:parent?.receiver});
  const global=scope(null,'global'),meta=new WeakMap(),decl=new WeakSet(),aliases=[],trees=[];
  function bind(n,s,file,init=null,constant=false,prefix=[]){
    const paths=new Map(bindingPaths(n,prefix));
    for(const id of bindingIds(n)){decl.add(id);if(!s.bindings.has(id.name))s.bindings.set(id.name,{name:id.name,scope:s,file,init:paths.has(id)?init:null,keys:paths.get(id)||[],constant:paths.has(id)&&constant});}
  }
  function functionScope(s){while(s.kind!=='global'&&s.kind!=='function')s=s.parent;return s;}
  for(const [file,source] of Object.entries(sources))trees.push([file,acorn.parse(source,{ecmaVersion:'latest',locations:true})]);
  function collect(n,s,file,parent,key){
    if(n.type==='FunctionDeclaration'||n.type==='ClassDeclaration')bind(n.id,s,file);
    if(funcs.has(n.type)){
      const outer=s;s=scope(s,'function');if(n.type==='ArrowFunctionExpression')s.receiver=outer.receiver;
      if(n.type==='FunctionExpression'&&n.id)bind(n.id,s,file);
      // Only direct methods of an object literal assigned to a named shared root.
      if(parent?.type==='Property'&&key==='value'){
        const object=meta.get(parent)?.parent,variable=meta.get(object)?.parent;
        if(object?.type==='ObjectExpression'&&variable?.type==='VariableDeclarator'&&Object.hasOwn(shared,variable.id?.name)&&outer===global)s.receiver=variable.id.name;
      }
      for(const p of n.params)bind(p,s,file);
    }else if(blocks.has(n.type)){
      s=scope(s,n.type==='StaticBlock'?'function':'block');
      if(n.type==='CatchClause')bind(n.param,s,file);
      if(n.type.startsWith('Class')&&n.id)bind(n.id,s,file);
    }
    meta.set(n,{s,file,parent,key});
    if(n.type==='VariableDeclaration')for(const d of n.declarations){
      const loop=parent?.type==='ForOfStatement'&&key==='left';
      bind(d.id,n.kind==='var'?functionScope(s):s,file,loop?parent.right:d.init,n.kind==='const',loop?['*']:[]);
    }
    for(const [k,c] of kids(n))collect(c,s,file,n,k);
  }
  for(const [file,tree] of trees)collect(tree,global,file,null,null);
  function resolve(n,name){for(let s=meta.get(n)?.s;s;s=s.parent)if(s.bindings.has(name))return s.bindings.get(name);return null;}
  function prop(n){return n.computed?n.property.type==='Literal'?String(n.property.value):'*':n.property.name;}
  function rooted(n,seen=new Set()){
    if(!n)return null;
    if(n.type==='ChainExpression')return rooted(n.expression,seen);
    if(n.type==='ThisExpression'){const base=meta.get(n)?.s.receiver;return base?{base,keys:[],via:'this'}:null;}
    if(n.type==='Identifier'){
      const b=resolve(n,n.name);if(b?.scope===global&&Object.hasOwn(shared,n.name))return {base:n.name,keys:[],via:'direct'};
      if(b?.constant&&b.init&&!seen.has(b)){seen.add(b);const a=rooted(b.init,seen);return a&&{...a,keys:[...a.keys,...b.keys],via:'const-alias'};}return null;
    }
    if(n.type==='MemberExpression'){
      const k=prop(n);if(n.object.type==='Identifier'&&['window','globalThis'].includes(n.object.name)&&!resolve(n.object,n.object.name)&&Object.hasOwn(shared,k))return {base:k,keys:[],via:'window'};
      const a=rooted(n.object,seen);return a&&{...a,keys:[...a.keys,k]};
    }return null;
  }
  const edges=new Map(),writes=[],effects={},foreignIdentifiers=[],exports=[],windowWrites=[];
  function record(n,r,kind){if(!r)return;const {file}=meta.get(n);const rule=shared[r.base],owner=typeof rule==='string'?rule:rule[r.keys[0]];writes.push({file,line:n.loc.start.line,field:[r.base,...r.keys].join('.'),via:r.via,kind,owner:owner||null,status:owner===file?'owned':owner?'foreign':'unclassified'});}
  function reference(n,parent,key){
    if(decl.has(n)||!parent)return false;
    if(parent.type==='MemberExpression'&&key==='property'&&!parent.computed)return false;
    if(['Property','MethodDefinition','PropertyDefinition'].includes(parent.type)&&key==='key'&&!parent.computed)return false;
    if(['LabeledStatement','BreakStatement','ContinueStatement'].includes(parent.type)&&key==='label')return false;
    return true;
  }
  function target(n,where){if(!n)return;if(n.type==='MemberExpression'){record(where,rooted(n),'write');return;}
    if(n.type==='Identifier'){const b=resolve(n,n.name),file=meta.get(where).file;if(b?.scope===global&&b.file!==file)foreignIdentifiers.push({name:n.name,owner:b.file,file,line:where.loc.start.line});return;}
    if(n.type==='ArrayPattern')n.elements.forEach(x=>target(x,where));if(n.type==='ObjectPattern')n.properties.forEach(p=>target(p.type==='RestElement'?p.argument:p.value,where));if(n.type==='AssignmentPattern')target(n.left,where);if(n.type==='RestElement')target(n.argument,where);
  }
  function scan(n,parent,key){const {file}=meta.get(n);
    if(n.type==='MemberExpression'&&n.object.type==='Identifier'&&['window','globalThis'].includes(n.object.name)&&!resolve(n.object,n.object.name)){
      const name=prop(n),b=global.bindings.get(name);
      if(b&&b.file!==file){const edge=file+' -> '+b.file;if(!edges.has(edge))edges.set(edge,new Set());edges.get(edge).add(name);}
    }
    if(n.type==='Identifier'&&reference(n,parent,key)){
      const b=resolve(n,n.name);if(b?.scope===global&&b.file!==file){const k=file+' -> '+b.file;if(!edges.has(k))edges.set(k,new Set());edges.get(k).add(n.name);}
    }
    if(n.type==='VariableDeclarator')for(const id of bindingIds(n.id)){
      const r=rooted(id);if(r?.via==='const-alias')aliases.push({file,line:n.loc.start.line,name:id.name,root:[r.base,...r.keys].join('.')});
    }
    if(n.type==='AssignmentExpression'){
      const r=rooted(n.left),rhs=rooted(n.right);
      if(n.left.type==='MemberExpression'&&n.left.object.type==='Identifier'&&['window','globalThis'].includes(n.left.object.name)&&!resolve(n.left.object,n.left.object.name))windowWrites.push({file,name:prop(n.left),operator:n.operator});
      // Explicit legacy publication is not a write into the shared object.
      if(n.operator==='='&&r?.via==='window'&&!r.keys.length&&rhs?.via==='direct'&&rhs.base===r.base&&!rhs.keys.length)exports.push({file,root:r.base});
      else target(n.left,n);
    }if(n.type==='UpdateExpression'||(n.type==='UnaryExpression'&&n.operator==='delete'))target(n.argument,n);
    if((n.type==='ForOfStatement'||n.type==='ForInStatement')&&n.left.type!=='VariableDeclaration')target(n.left,n);
    if(n.type==='NewExpression'&&n.callee.type==='Identifier'&&['WebSocket','MutationObserver','ResizeObserver','IntersectionObserver','EventSource','AbortController','Audio'].includes(n.callee.name)&&!resolve(n.callee,n.callee.name))effects[file+' new '+n.callee.name]=(effects[file+' new '+n.callee.name]||0)+1;
    if(n.type==='CallExpression'){
      const c=n.callee;if(c.type==='MemberExpression'){
        const k=prop(c),r=rooted(c.object);if(r&&mutators.has(k))record(n,r,'method:'+k);
        if(c.object.type==='Identifier'&&!resolve(c.object,c.object.name)){
          if(c.object.name==='Object'&&bulk.has(k)){
            const base=rooted(n.arguments[0]);if(base){if(k==='assign'&&n.arguments.slice(1).every(a=>a.type==='ObjectExpression'&&a.properties.every(p=>p.type==='Property'&&!p.computed)))for(const a of n.arguments.slice(1))for(const p of a.properties)record(n,{...base,keys:[...base.keys,p.key.name??String(p.key.value)]},'Object.assign');else record(n,{...base,keys:[...base.keys,'*']},'Object.'+k);}
          }
          if(c.object.name==='Reflect'&&['set','deleteProperty','defineProperty','setPrototypeOf'].includes(k)){const r=rooted(n.arguments[0]);if(r)record(n,{...r,keys:[...r.keys,n.arguments[1]?.type==='Literal'?String(n.arguments[1].value):'*']},'Reflect.'+k);}
        }
        if(['addEventListener','removeEventListener'].includes(k)&&c.object.type==='Identifier'&&['document','window'].includes(c.object.name)&&!resolve(c.object,c.object.name))effects[file+' '+c.object.name+'.'+k]=(effects[file+' '+c.object.name+'.'+k]||0)+1;
      }else if(c.type==='Identifier'&&['setTimeout','setInterval','requestAnimationFrame','fetch'].includes(c.name)&&!resolve(c,c.name))effects[file+' '+c.name]=(effects[file+' '+c.name]||0)+1;
    }
    for(const [k,c] of kids(n))scan(c,n,k);
  }
  for(const [,tree] of trees)scan(tree,null,null);
  const graph=Object.fromEntries([...edges].sort().map(([k,v])=>[k,[...v].sort()]));const names=Object.keys(sources).sort();
  const reach=new Map(names.map(n=>[n,new Set([n])]));for(const edge of Object.keys(graph)){const [a,b]=edge.split(' -> ');reach.get(a).add(b);}
  for(const k of names)for(const a of names)if(reach.get(a).has(k))for(const b of reach.get(k))reach.get(a).add(b);
  const components=[];for(const a of names)if(!components.some(c=>c.includes(a)))components.push(names.filter(b=>reach.get(a).has(b)&&reach.get(b).has(a)));
  return {declarations:global.bindings.size,owners:Object.fromEntries([...global.bindings].sort(([a],[b])=>a.localeCompare(b)).map(([k,v])=>[k,v.file])),graph,components,aliases,writes,foreignIdentifiers,effects,exports,windowWrites};
}
function selfTest(){const A='06-library.js',B='07-playback.js',C='02-session-locale.js';
 const r=audit({[A]:'const State={tracks:[],audio:null}; function owner(){const alias=State.tracks;alias.push(1);}',[B]:'function bad(){const s=State;const list=s.tracks;list.push(1);window.State.tracks=[];Object.assign(s,{tracks:[]});Reflect.set(s,"tracks",[]);delete s.tracks; } function shadow(State){State.tracks=[];} function local(){let State={};State.tracks=[];} const BrowserPlayback={queue:[],add(){this.queue.push(1);}};',[C]:'function read(){return State.tracks;}'});
 assert.equal(r.writes.filter(x=>x.status==='foreign').length,5);assert.equal(r.writes.filter(x=>x.status==='owned').length,2);assert.equal(r.foreignIdentifiers.length,0);assert.ok(r.graph[B+' -> '+A].includes('State'));assert.deepEqual(r.components,[[C],[A],[B]]);
 const bounded=audit({[A]:'const State={tracks:[]};',[B]:'function f(){const {tracks:list}=State;list.push(1);const [row]=State.tracks;row.title="x";for(const item of State.tracks){item.rating=1;}}'});assert.equal(bounded.writes.filter(x=>x.status==='foreign').length,3);
 const cyc=audit({a:'const a=()=>b();',b:'const b=()=>a();'});assert.deepEqual(cyc.components,[['a','b']]);
 const d=audit({[A]:'const State={tracks:[]};let v=0;',[B]:'function f(k){State[k]=1;v++;} function g(v){v++;}'});assert.equal(d.writes[0].status,'unclassified');assert.equal(d.foreignIdentifiers.length,1);
 console.error('PASS: alias chain, window alias, bulk/Reflect/delete, shadowed locals/parameters, owner this, graph/cycle, dynamic key and foreign identifier controls');
}
if(require.main===module){selfTest();const args=process.argv.slice(2),folder=args.find(x=>!x.startsWith('--'))||path.join(__dirname,'../crates/michi-api/webui-js');const sources=Object.fromEntries(fs.readdirSync(folder).filter(n=>n.endsWith('.js')).sort().map(n=>[n,fs.readFileSync(path.join(folder,n),'utf8')]));const r=audit(sources);console.log(JSON.stringify(r,null,2));if(args.includes('--check')){
 const baseline=JSON.parse(fs.readFileSync(path.join(__dirname,'webui_qh_dependency_edges.json'),'utf8'));
 const extra=Object.keys(r.graph).filter(e=>!baseline.edges.includes(e));
 const extraExports=r.exports.filter(e=>!baseline.exports.some(x=>x.file===e.file&&x.root===e.root));
 const extraEffects=Object.entries(r.effects).filter(([k,v])=>v>(baseline.effects[k]||0));
 const counts=entries=>entries.reduce((m,e)=>(m[JSON.stringify(e)]=(m[JSON.stringify(e)]||0)+1,m),{});
 const oldWindow=counts(baseline.windowWrites),extraWindow=Object.entries(counts(r.windowWrites)).filter(([k,v])=>v>(oldWindow[k]||0));
 if(r.foreignIdentifiers.length||r.writes.some(x=>x.status!=='owned')||extra.length||extraExports.length||extraEffects.length||extraWindow.length){console.error(JSON.stringify({extra,extraExports,extraEffects,extraWindow,foreign:r.writes.filter(x=>x.status!=='owned'),foreignIdentifiers:r.foreignIdentifiers}));process.exitCode=1;}
 else console.error('PASS: no new domain edge, tracked global effect site or shared export; no foreign/unclassified tracked write');
 }}
module.exports={audit};
