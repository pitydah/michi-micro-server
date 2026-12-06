#!/usr/bin/env python3
"""Controlled repeated UI/resource cycle; Chromium CDP, no real backend/audio.
Post-GC counts are diagnostic samples, not proof of leak-free production.
"""
import json, os
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML,CSS,JS,CATALOG,STATIC
from test_webui_qh_lifecycle import SETUP

CYCLES='''async count=>{
  for(let i=0;i<count;i++){
    AuthSession.state='authenticated';AuthSession.user={id:'u'+i,username:'fixture'};
    showSection('library');const host=$('#library-table'),button=document.createElement('button');button.textContent='Fixture';host.replaceChildren(button);button.focus();qhModalSync();showModal('Title','Body','Confirm',()=>{});qhModalSync();host.replaceChildren();await drain();closeModal();qhModalSync();
    const audio=getAudio();audio.volume=.5;qhStopBrowserAudio(true);
    window.fetch=async()=>new Response(JSON.stringify(window.fixtureCatalog));check(await loadI18n('en'),'locale read failed');
    await exportHistory();
    AuthSession.state='anonymous';teardownProtected();qhModalSync();await drain();
    check(qhRequestScope.pending()===0&&!qhLocaleReads.pending()&&qhSessionPolls.pending()===0&&State.audio===null&&!qhModalReturn.has($('#modal-overlay'))&&!document.querySelector('a[download]'),'resource still owned after teardown');
    check([...timers.values()].every(x=>!x.interval),'interval survived teardown');
  }
}'''

def main():
    with sync_playwright() as p:
        b=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox'])
        page=b.new_page(viewport={'width':1024,'height':768});errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort());page.set_content(HTML);page.add_style_tag(content=CSS);page.evaluate(SETUP);page.add_script_tag(content=JS)
        page.evaluate('''catalog=>{window.fixtureCatalog=catalog;_i18n=catalog;qhModalInit();MichiAPI.exportHistory=async()=>({history:[]});HTMLAnchorElement.prototype.click=function(){};}''',CATALOG)
        cdp=page.context.new_cdp_session(page);samples=[]
        # Warm up the actual renderers before checking bounded growth. The
        # ceilings are generous to accommodate V8/Chromium bookkeeping;
        # retained-resource checks above remain exact on every cycle.
        for cycles,total in [(10,10),(25,35),(25,60)]:
            page.evaluate(CYCLES,cycles);cdp.send('HeapProfiler.collectGarbage');cdp.send('HeapProfiler.collectGarbage');sample={'cycles':total,**cdp.send('Memory.getDOMCounters'),'usedHeapBytes':int(cdp.send('Runtime.getHeapUsage')['usedSize'])};samples.append(sample);print(json.dumps(sample),flush=True)
        first=samples[0]
        for sample in samples[1:]:
            assert sample['documents']<=first['documents']+1,samples
            assert sample['nodes']<=first['nodes']+128,samples
            assert sample['jsEventListeners']<=first['jsEventListeners']+16,samples
            assert sample['usedHeapBytes']<=first['usedHeapBytes']+1048576,samples
        assert not errors,errors
        b.close()
    print('PASS 60 controlled cycles; post-GC growth ceilings: documents +1, DOM nodes +128, JS listeners +16, heap +1 MiB. No real media/server or universal leak guarantee.')
if __name__=='__main__':main()
