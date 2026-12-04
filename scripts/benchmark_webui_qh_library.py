#!/usr/bin/env python3
"""Optional interleaved frontend comparison, not an absolute CI timing gate."""
import argparse
import hashlib
import json
import math
import os
import platform
import statistics
from pathlib import Path
from playwright.sync_api import sync_playwright
from test_webui_qh_render_budget import HTML, CSS, CATALOG, TRACKS, SETUP, JS

BENCH=r'''({tracks})=>{showSection('library');const h=$('#library-table'),view={kind:'catalog',state:'ready'},ts=[];for(let i=0;i<15;i++){const now=performance.now();renderTracks(tracks,'library-table',view,tracks);void h.offsetHeight;if(i>=3)ts.push(performance.now()-now);}if(!h.offsetHeight||h.querySelectorAll('tbody tr').length!==100)throw Error('not visible');return ts;}'''

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--baseline',required=True,type=Path,help='Authenticated prior distributed app.js')
    args=parser.parse_args()
    sources={'A':args.baseline.read_text(),'B':JS}
    with sync_playwright() as p:
        browser=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox'])
        print(json.dumps({'chromium':browser.version,'platform':platform.platform(),'logical_cpus':os.cpu_count(),'order':'ABBA','cpu_throttle':4,'rows':100,'warmup_per_block':3,'samples_per_block':12,'sha256':{k:hashlib.sha256(v.encode()).hexdigest() for k,v in sources.items()}}),flush=True)
        for width,theme in [(390,'dark'),(1440,'light')]:
            results={'A':[],'B':[]}
            for version in 'ABBA':
                page=browser.new_page(viewport={'width':width,'height':850},reduced_motion='reduce')
                errors=[];page.on('pageerror',lambda e:errors.append(str(e)));page.route('**/*',lambda r:r.abort())
                page.set_content(HTML);page.add_style_tag(content=CSS);page.evaluate(SETUP);page.add_script_tag(content=sources[version])
                page.evaluate('(cat)=>{_i18n=cat;AuthSession.state="authenticated";AuthSession.user={id:"fixture",username:"fixture"}}',CATALOG)
                page.evaluate('(theme)=>document.documentElement.dataset.theme=theme',theme);tracks=page.evaluate(TRACKS)
                cdp=page.context.new_cdp_session(page);cdp.send('Emulation.setCPUThrottlingRate',{'rate':4})
                ts=page.evaluate(BENCH,{'tracks':tracks});assert not errors,errors;results[version]+=ts;page.close()
                print(json.dumps({'width':width,'block':version,'p50_ms':round(statistics.median(ts),2)}),flush=True)
            for version,ts in results.items():
                print(json.dumps({'width':width,'version':version,'n':len(ts),'p50_ms':round(statistics.median(ts),2),'p95_ms':round(sorted(ts)[math.ceil(.95*len(ts))-1],2),'samples_ms':[round(x,3) for x in ts]}),flush=True)
        browser.close()

if __name__=='__main__':main()
