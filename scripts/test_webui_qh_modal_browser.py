#!/usr/bin/env python3
"""Offline browser fixture for QH modal coordination; no backend or external assets."""
import os, pathlib, re, json
from playwright.sync_api import sync_playwright
BASE=pathlib.Path(__file__).resolve().parents[1]/'crates/michi-api/static'
source=(BASE/'app.js').read_text()
manager=source[source.index('// QH modal coordinator:'):source.index("document.addEventListener('DOMContentLoaded',qhModalInit);")+len("document.addEventListener('DOMContentLoaded',qhModalInit);")]
static_actions=source[source.index('// K18: static UI actions,'):];
html=(BASE/'index.html').read_text()
# Actual static dialogs, not an invented markup representation.
start=html.index('<div class="modal-overlay hidden" id="modal-overlay"')
end=html.index('<script src="/static/app.js',start)
dialogs=html[start:end]
css=(BASE/'styles.css').read_text()
css=css[css.index('/* QH modal focus coordinator:'):]
# Minimal original layout assumptions; no claim about complete shell.
fixture_css='''*{box-sizing:border-box}body{font-family:system-ui;background:#fff;color:#17212b}.hidden{display:none!important}.modal-overlay{position:fixed;z-index:1100;inset:0;display:grid;place-items:center;padding:16px;background:#0007}.modal{background:white;border:1px solid #647789;width:100%;padding:24px}.modal-actions,.panel-row{display:flex;gap:8px}.panel-input{font:inherit}.btn,.tab{font:inherit}.panel-row{margin:8px 0}[data-theme=dark] body{background:#0d1117;color:#e9f0f7}[data-theme=dark] .modal{background:#171e27;color:#e9f0f7}button:focus-visible,input:focus-visible{outline:2px solid #176285}'''
# Exercise production coordinator with simple stand-ins for each close handler.
setup=r'''const $=s=>document.querySelector(s);let qhOutputBusy=false, played=0,searched=0;
function close(id){document.getElementById(id)?.classList.add('hidden');}
function closeModal(){close('modal-overlay');}function closeAuthModal(){close('auth-overlay');}function closeTrackDetailModal(){close('track-detail-modal');}function closeReceiverDiagnosticsModal(){close('receiver-diagnostics-modal');}function closeOutputSelectorModal(){document.getElementById('output-selector-modal')?.remove();}
function open(id){document.getElementById(id).classList.remove('hidden');}
document.addEventListener('keydown',e=>{if(e.key===' ')played++;if(e.ctrlKey&&e.key==='k')searched++;});
'''
with sync_playwright() as p:
 browser=p.chromium.launch(executable_path=os.environ.get('CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox'])
 count=0
 for w,h in [(320,720),(390,844),(768,1024),(1440,900)]:
  for theme in ['light','dark']:
   page=browser.new_page(viewport={'width':w,'height':h});errors=[];page.on('pageerror',lambda e:errors.append(str(e)))
   page.set_content(f'<html data-theme="{theme}"><head><style>{fixture_css}{css}</style></head><body><main id="outside"><button id="trigger">Open</button><input id="bg"></main><div id="permanent" inert>Already inert</div>{dialogs}</body></html>')
   page.add_script_tag(content=setup+manager+'\nqhModalInit();\n'+static_actions)
   page.locator('#trigger').focus();page.evaluate("open('auth-overlay')")
   page.wait_for_function("document.activeElement.id==='auth-username'")
   assert page.locator('#outside').evaluate('(e)=>e.inert')
   assert page.locator('#auth-username').evaluate('(e)=>e.labels[0].textContent')=='Username'
   page.locator('#auth-password').focus();page.keyboard.type('pass word');assert page.locator('#auth-password').input_value()=='pass word';assert page.evaluate('played')==0
   page.keyboard.press('Control+k');assert page.evaluate('searched')==0
   page.locator('#auth-submit-btn').focus();page.keyboard.press('Tab');assert page.evaluate("document.activeElement.id==='auth-tab-login'")
   page.keyboard.press('Shift+Tab');assert page.evaluate("document.activeElement.id==='auth-submit-btn'")
   page.keyboard.press('Escape');page.wait_for_function("document.activeElement.id==='trigger'")
   assert not page.locator('#outside').evaluate('(e)=>e.inert');assert page.locator('#permanent').evaluate('(e)=>e.inert')
   # A confirmation opened over a diagnostic must win even though earlier in document order.
   page.evaluate("open('receiver-diagnostics-modal');document.querySelector('#rd-modal-body').innerHTML='<button id=\"nested\">Confirm removal</button>'")
   page.evaluate("document.querySelector('#rd-modal-body').insertAdjacentHTML('beforeend','<details><summary id=\"sum\">Details</summary><p>Content</p></details>')")
   page.locator('#sum').focus();page.keyboard.press('Space');assert page.evaluate("document.querySelector('#sum').parentElement.open") and page.evaluate('played')==0
   page.locator('#nested').focus();page.evaluate("open('modal-overlay')")
   page.wait_for_function("document.querySelector('#modal-overlay').dataset.qhModalTop==='true'")
   assert page.locator('#receiver-diagnostics-modal').evaluate('(e)=>e.inert')
   assert page.evaluate("getComputedStyle(document.querySelector('#modal-overlay')).zIndex")=='1400'
   page.keyboard.press('Escape');page.wait_for_function("document.activeElement.id==='nested'")
   assert not page.locator('#receiver-diagnostics-modal').evaluate('(e)=>e.inert')
   assert page.locator('#modal-overlay').evaluate('(e)=>e.classList.contains("hidden")')
   page.keyboard.press('Escape');page.wait_for_function("document.activeElement.id==='trigger'")
   # Native dialog retains native Escape; global shortcut is blocked.
   page.evaluate("const d=document.createElement('dialog');d.id='native';d.innerHTML='<button id=\"native-close\">Cancel</button>';document.body.append(d);d.showModal();")
   page.wait_for_function("document.querySelector('#native').dataset.qhModalTop==='true'")
   page.keyboard.press('Control+k');assert page.evaluate('searched')==0
   page.keyboard.press('Escape');page.wait_for_function("!document.querySelector('#native').open")
   page.wait_for_function("!document.querySelector('#outside').inert")
   # Long detail content can scroll; action buttons remain reachable at narrow sizes.
   page.evaluate("open('track-detail-modal');document.querySelector('#td-modal-body').textContent='Long title '.repeat(300)")
   page.wait_for_function("document.querySelector('#track-detail-modal').dataset.qhModalTop==='true'")
   panel=page.locator('#track-detail-modal .modal');assert panel.evaluate('(e)=>e.scrollHeight>e.clientHeight')
   assert page.evaluate('document.documentElement.scrollWidth<=innerWidth')
   page.keyboard.press('Escape');assert not errors,errors
   print(f'PASS {w}x{h} {theme}',flush=True);count+=1;page.close()
 browser.close()
 print(f'{count}/8 modal scenes PASS')
