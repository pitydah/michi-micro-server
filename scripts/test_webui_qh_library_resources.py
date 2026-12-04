#!/usr/bin/env python3
"""Repeated full-page library renders, authenticated mock data, real Chromium CDP."""
import json, os
from playwright.sync_api import sync_playwright
from test_webui_qh_render_budget import HTML,CSS,CATALOG,TRACKS,SETUP,JS

CYCLE=r'''({count,tracks})=>{showSection('library');const h=$('#library-table'),view={kind:'catalog',state:'ready'};for(let i=0;i<count;i++){renderTracks(tracks,'library-table',view,tracks);void h.offsetHeight;if(h.querySelectorAll('tbody tr').length!==100)throw Error('row count');}return h.offsetHeight;}'''
def main():
    with sync_playwright() as p:
        browser=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox'])
        for width,theme in [(390,'dark'),(1440,'light')]:
            page=browser.new_page(viewport={'width':width,'height':850},reduced_motion='reduce');errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort())
            page.set_content(HTML);page.add_style_tag(content=CSS);page.evaluate(SETUP);page.add_script_tag(content=JS)
            page.evaluate('(cat)=>{_i18n=cat;AuthSession.state="authenticated";AuthSession.user={id:"fixture",username:"fixture"}}',CATALOG)
            page.evaluate('(theme)=>document.documentElement.dataset.theme=theme',theme);tracks=page.evaluate(TRACKS)
            cdp=page.context.new_cdp_session(page);samples=[]
            for count,total in [(10,10),(25,35),(25,60)]:
                assert page.evaluate(CYCLE,{'count':count,'tracks':tracks})>0
                cdp.send('HeapProfiler.collectGarbage');cdp.send('HeapProfiler.collectGarbage')
                sample={'width':width,'renders':total,**cdp.send('Memory.getDOMCounters'),'usedHeapBytes':int(cdp.send('Runtime.getHeapUsage')['usedSize'])}
                samples.append(sample);print(json.dumps(sample),flush=True)
            first=samples[0]
            for sample in samples[1:]:
                assert sample['documents']<=first['documents']+1,samples
                assert sample['nodes']<=first['nodes']+128,samples
                assert sample['jsEventListeners']<=first['jsEventListeners']+16,samples
                assert sample['usedHeapBytes']<=first['usedHeapBytes']+1048576,samples
            assert not errors,errors;page.close()
        browser.close()
    print('PASS 120 library renders (60 per viewport), bounded post-GC growth; mock API, no production guarantee.')
if __name__=='__main__':main()
