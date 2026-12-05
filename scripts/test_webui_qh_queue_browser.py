"""Queue UI regression: production render/read/jump code, CSS and English catalog; fake API.
Run after applying the cumulative patch: python scripts/test_webui_qh_queue_browser.py
"""
from pathlib import Path
from playwright.sync_api import sync_playwright
import os,json,re
ROOT=Path(__file__).resolve().parents[1]/'crates/michi-api/static'
source=(ROOT/'app.js').read_text();html=(ROOT/'index.html').read_text();css=(ROOT/'styles.css').read_text();locale=json.loads((ROOT/'i18n/en.json').read_text())
code=source[source.index('let qhQueueRead='):source.index('let qhPlaybackStateRead=')]
queue=re.search(r'<h4[^>]*><span data-i18n="qh.ui.up_next".*?</h4>',html).group(0)+re.search(r'<div id="queue-content">.*?</div>',html).group(0)
fixture='<!doctype html><meta charset="utf-8"><style>'+css+'\nbody{margin:0;padding:12px;display:block;overflow:auto;background:var(--qh-canvas);color:var(--qh-text)}#fixture{width:min(100%,350px);min-width:0}</style><main id="fixture">'+queue+'</main>'
setup=r'''const $=s=>document.querySelector(s),AuthSession={state:'authenticated'},ServerPlayback={outputTarget:'server'},State={allTracks:[],queue:[]};let qhLibraryEpoch=1;
const id=n=>`00000000-0000-4000-8000-${String(n).padStart(12,'0')}`,qhValidTrackId=s=>typeof s==='string'&&/^[\da-f]{8}-(?:[\da-f]{4}-){3}[\da-f]{12}$/i.test(s);
const t=k=>dictionary[k]||k,canPerformProtectedAction=()=>AuthSession.state==='authenticated',showToast=(...a)=>toasts.push(a),toasts=[],jumps=[];
const BrowserPlayback={queue:[],renderQueue(){renderQueue(this.queue,-1)},jumpToIndex(p){jumps.push(p)}},loadCanonicalPlaybackState=async()=>{};
let fail=false,items=[{id:id(1),track_id:id(5),position:0},{id:id(2),track_id:id(6),position:1}],currentIndex=null;
State.allTracks=[{id:id(5),title:'<img src=x onerror=alert(1)> '+('Long-track-name-'.repeat(20))},{id:id(6),title:'Second track'}];
const MichiAPI={queue:async()=>{if(fail)throw Error('offline');return {queue_id:id(99),items_count:items.length,items,current_index:currentIndex,current_track_id:currentIndex===null?null:items[currentIndex].track_id}},jumpQueue:async p=>jumps.push(p)};
'''
with sync_playwright() as p:
 exe=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium');browser=p.chromium.launch(executable_path=exe if Path(exe).exists() else None,args=['--no-sandbox']);count=0
 for width,height in [(320,720),(390,844),(768,1024),(1440,900)]:
  for theme in ['light','dark']:
   page=browser.new_page(viewport={'width':width,'height':height},reduced_motion='reduce');errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort());page.set_content(fixture)
   page.evaluate('(theme)=>document.documentElement.dataset.theme=theme',theme);page.add_script_tag(content='const dictionary='+json.dumps(locale)+';'+setup+source[source.index('const qhLocaleBindings'):source.index('function applyI18n()')]+code)
   assert page.evaluate('loadCanonicalQueue()');assert page.locator('.qh-queue-row').count()==2;assert page.locator('[aria-current=true]').count()==0;assert page.locator('#queue-content img').count()==0
   assert page.evaluate('document.documentElement.scrollWidth<=innerWidth+1');assert page.locator('.qh-queue-jump').first.bounding_box()['height']>=44
   page.locator('.qh-queue-jump').first.focus();page.evaluate('currentIndex=1;loadCanonicalQueue()');assert page.locator('.qh-queue-jump').first.evaluate('(e)=>document.activeElement===e');assert page.locator('.qh-queue-row[aria-current=true]').count()==1
   page.evaluate('items[0]={id:id(10),track_id:id(5),position:0}');page.locator('.qh-queue-jump').first.click();page.wait_for_function('toasts.length===1');assert page.evaluate('jumps.length')==0
   page.evaluate('fail=true;loadCanonicalQueue()');assert page.locator('.qh-queue-row').count()==0;assert page.get_by_role('button',name=locale['common.retry']).is_visible();assert page.locator('#queue-content').inner_text().startswith(locale['qh.queue.unavailable'])
   page.evaluate('fail=false;items=[];currentIndex=null');page.get_by_role('button',name=locale['common.retry']).click();page.wait_for_function('document.querySelector("#queue-content").textContent===dictionary.queue_empty');assert not errors,errors
   count+=1;page.close()
 browser.close();print(f'{count}/8 queue scenes PASS (production queue code/CSS, mocked API).')
