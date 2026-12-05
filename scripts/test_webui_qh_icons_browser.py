"""Local 49-icon asset audit and browser state test. Does not emulate Axum or prove brand artwork delivery.
Run with Playwright/Chromium: python scripts/test_webui_qh_icons_browser.py.
"""
import json,re,os,base64,xml.etree.ElementTree as ET
from pathlib import Path
from playwright.sync_api import sync_playwright
ROOT=Path(__file__).resolve().parents[1]/'crates/michi-api'
STATIC=ROOT/'static'
CSS=(STATIC/'styles.css').read_text()
JS=(STATIC/'app.js').read_text()
HTML=(STATIC/'index.html').read_text()
icons=STATIC/'assets/icons/fluent'
allow=set(json.loads(re.search(r'const MICHI_FLUENT_ICONS = new Set\((\[.*?\])\)',JS).group(1)))
assets={p.stem:p for p in icons.glob('*.svg')}
assert len(allow)==49 and allow==set(assets)
route=(ROOT/'src/static_files.rs').read_text()
assert set(re.findall(r'"([a-z-]+)\.svg" => include_str!\("../static/assets/icons/fluent/',route))==allow
assert set(re.findall(r'mask-image:\s*url\([\'\"]?/static/assets/icons/fluent/([a-z-]+)\.svg',CSS))==allow
for name,path in assets.items():
    svg=ET.parse(path).getroot();assert svg.tag.endswith('svg') and svg.get('viewBox')=='0 0 24 24',name
    assert not any(x.tag.split('}')[-1] in ('script','foreignObject') for x in svg.iter()),name
    assert all(not re.search(r'(^on|href$)',k,re.I) for x in svg.iter() for k in x.attrib),name
assert all(x in HTML for x in ['/static/assets/michi-micro-server.svg','/static/assets/michi-micro-server-192.png','/static/assets/michi-micro-server-180.png','/manifest.json'])
assert not re.search(r'[\U0001f300-\U0001faff\u2600-\u27bf]|<svg\b',JS+HTML)
icons_html=''.join(f'<button class="icon-btn" aria-label="{name}" aria-pressed="false"><span aria-hidden="true" class="ui-icon fluent-{name}"></span></button>' for name in sorted(allow))
# Use actual masks and production CSS; the gallery layout below is intentionally a test fixture.
fixture_css=re.sub(r'/static/assets/icons/fluent/([a-z-]+)\.svg',lambda m:'data:image/svg+xml;base64,'+base64.b64encode(assets[m.group(1)].read_bytes()).decode('ascii'),CSS)
fixture='<!doctype html><meta charset="utf-8"><style>'+fixture_css+'\nbody{margin:0;padding:8px;background:var(--qh-surface);color:var(--qh-text);overflow:auto} #gallery{display:grid;grid-template-columns:repeat(auto-fit,minmax(48px,1fr));gap:8px} #gallery button{color:var(--qh-text);background:var(--qh-raised);border:1px solid var(--qh-control-border);width:44px;height:44px;display:grid;place-items:center} #gallery button[aria-pressed="true"]{color:var(--qh-accent)} #gallery button:disabled{opacity:.5}</style><main id="gallery">'+icons_html+'</main>'
with sync_playwright() as p:
    exe=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium');browser=p.chromium.launch(executable_path=exe if Path(exe).exists() else None,args=['--no-sandbox']);count=0
    for width,height in [(320,720),(390,844),(768,1024),(1440,900)]:
      for theme in ['light','dark']:
       for forced in ['none','active']:
        page=browser.new_page(viewport={'width':width,'height':height},forced_colors=forced,reduced_motion='reduce')
        errors=[];page.on('pageerror',lambda e:errors.append(str(e)))
        page.route('**/*',lambda r:r.abort())
        page.set_content(fixture);page.evaluate('(theme)=>document.documentElement.dataset.theme=theme',theme)
        assert page.evaluate(r"""async()=>{const icons=Array.from(document.querySelectorAll('#gallery .ui-icon'));const loads=await Promise.all(icons.map(async e=>{const m=getComputedStyle(e).maskImage.match(/^url\(["']?(data:image\/svg\+xml;base64,[^"')]+)["']?\)$/);if(!m)return false;const img=new Image();img.src=m[1];try{await img.decode();return img.naturalWidth>0;}catch(_){return false}}));return loads.length===49&&loads.every(Boolean)}""")
        assert page.evaluate('''()=>Array.from(document.querySelectorAll('#gallery .ui-icon')).every(e=>{const c=getComputedStyle(e),r=e.getBoundingClientRect();return r.width>0&&r.height>0&&c.maskImage!=='none'&&c.backgroundColor!=='rgba(0, 0, 0, 0)'})''')
        first=page.get_by_role('button',name='add',exact=True);first.focus();page.keyboard.press('Tab');assert page.evaluate('document.activeElement.getAttribute("aria-label")')=='advanced';page.keyboard.press('Shift+Tab');assert first.evaluate('(e)=>e===document.activeElement')
        assert first.evaluate('(e)=>getComputedStyle(e).outlineStyle')!='none'
        first.evaluate('(e)=>e.setAttribute("aria-pressed","true")');first.hover();assert first.get_attribute('aria-pressed')=='true';first.evaluate('(e)=>e.disabled=true');assert first.is_disabled()
        assert page.evaluate('document.documentElement.scrollWidth<=innerWidth+1') and not errors,(width,theme,forced,errors)
        if forced=='active':assert first.locator('.ui-icon').evaluate('(e)=>getComputedStyle(e).forcedColorAdjust')=='none'
        count+=1;page.close()
    browser.close();print(f'{count}/16 icon gallery scenes PASS, 49 assets each (normal/forced colors, light/dark).')
