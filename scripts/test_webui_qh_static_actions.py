#!/usr/bin/env python3
"""K18 DEV03: actual static registry/markup dispatch and detached rating safety.
The 70 migrated action specifications below are retained from the original HTML.
No backend action is executed by dispatch fixtures.
"""
import json, os, re
from pathlib import Path
from playwright.sync_api import sync_playwright
from test_webui_qh_shell import HTML, CSS, JS, CATALOG, STATIC
from check_webui_action_contracts import check_static_action_bindings
ROOT=STATIC.parents[2]
EXPECTED=json.loads(r'''{
  "toggle-navigation-false": [
    [
      "toggleNavigation",
      false
    ]
  ],
  "show-section-dashboard": [
    [
      "showSection",
      "dashboard"
    ]
  ],
  "show-section-library": [
    [
      "showSection",
      "library"
    ]
  ],
  "show-section-playlists": [
    [
      "showSection",
      "playlists"
    ]
  ],
  "show-section-broadcast": [
    [
      "showSection",
      "broadcast"
    ]
  ],
  "show-section-scan": [
    [
      "showSection",
      "scan"
    ]
  ],
  "show-section-michilink": [
    [
      "showSection",
      "michilink"
    ]
  ],
  "show-section-status": [
    [
      "showSection",
      "status"
    ]
  ],
  "show-section-settings": [
    [
      "showSection",
      "settings"
    ]
  ],
  "show-section-history": [
    [
      "showSection",
      "history"
    ]
  ],
  "show-section-chains": [
    [
      "showSection",
      "chains"
    ]
  ],
  "toggle-navigation": [
    [
      "toggleNavigation"
    ]
  ],
  "toggle-theme": [
    [
      "toggleTheme"
    ]
  ],
  "handle-scan": [
    [
      "handleScan"
    ]
  ],
  "test-michi-link": [
    [
      "testMichiLink"
    ]
  ],
  "play-pause": [
    [
      "playPause"
    ]
  ],
  "show-section-settings-qh-find-navigate-library-settings-file-input": [
    [
      "showSection",
      "settings"
    ],
    [
      "qhFindNavigate",
      "library",
      "#settings-file-input"
    ]
  ],
  "generate-home-enrollment-qr": [
    [
      "generateHomeEnrollmentQr"
    ]
  ],
  "refresh-home-enrollment-requests": [
    [
      "refreshHomeEnrollmentRequests"
    ]
  ],
  "load-pairing-sessions": [
    [
      "loadPairingSessions"
    ]
  ],
  "generate-qr": [
    [
      "generateQR"
    ]
  ],
  "copy-server-url": [
    [
      "copyServerUrl"
    ]
  ],
  "load-air-cat-status": [
    [
      "loadAirCatStatus"
    ]
  ],
  "load-discovery-diagnostics": [
    [
      "loadDiscoveryDiagnostics"
    ]
  ],
  "show-section-settings-qh-find-navigate-library-sync-playlist-name": [
    [
      "showSection",
      "settings"
    ],
    [
      "qhFindNavigate",
      "library",
      "#sync-playlist-name"
    ]
  ],
  "create-smart-playlist": [
    [
      "createSmartPlaylist"
    ]
  ],
  "download-backup": [
    [
      "downloadBackup"
    ]
  ],
  "add-source": [
    [
      "addSource"
    ]
  ],
  "set-theme-dark-true": [
    [
      "setTheme",
      "dark",
      true
    ]
  ],
  "set-theme-light-true": [
    [
      "setTheme",
      "light",
      true
    ]
  ],
  "set-theme-system-true": [
    [
      "setTheme",
      "system",
      true
    ]
  ],
  "upload-file": [
    [
      "uploadFile"
    ]
  ],
  "qh-load-playlist-picker": [
    [
      "qhLoadPlaylistPicker"
    ]
  ],
  "sync-playlist": [
    [
      "syncPlaylist"
    ]
  ],
  "qh-fill-handoff": [
    [
      "qhFillHandoff"
    ]
  ],
  "show-output-selector-modal-true": [
    [
      "showOutputSelectorModal",
      true
    ]
  ],
  "qh-confirm-handoff": [
    [
      "qhConfirmHandoff"
    ]
  ],
  "transfer-handoff": [
    [
      "transferHandoff"
    ]
  ],
  "qh-load-room-picker": [
    [
      "qhLoadRoomPicker"
    ]
  ],
  "create-room-group": [
    [
      "createRoomGroup"
    ]
  ],
  "load-integrations": [
    [
      "loadIntegrations"
    ]
  ],
  "save-listen-brainz-token": [
    [
      "saveListenBrainzToken"
    ]
  ],
  "test-listen-brainz": [
    [
      "testListenBrainz"
    ]
  ],
  "disconnect-listen-brainz": [
    [
      "disconnectListenBrainz"
    ]
  ],
  "save-last-fm-token": [
    [
      "saveLastFmToken"
    ]
  ],
  "test-last-fm": [
    [
      "testLastFm"
    ]
  ],
  "disconnect-last-fm": [
    [
      "disconnectLastFm"
    ]
  ],
  "set-webhook": [
    [
      "setWebhook"
    ]
  ],
  "test-webhook": [
    [
      "testWebhook"
    ]
  ],
  "delete-webhook": [
    [
      "deleteWebhook"
    ]
  ],
  "create-snapshot": [
    [
      "createSnapshot"
    ]
  ],
  "restore-backup": [
    [
      "restoreBackup"
    ]
  ],
  "verify-integrity": [
    [
      "verifyIntegrity"
    ]
  ],
  "add-sync-peer": [
    [
      "addSyncPeer"
    ]
  ],
  "load-diagnostics": [
    [
      "loadDiagnostics"
    ]
  ],
  "load-jobs": [
    [
      "loadJobs"
    ]
  ],
  "export-history": [
    [
      "exportHistory"
    ]
  ],
  "clear-history": [
    [
      "clearHistory"
    ]
  ],
  "create-chain": [
    [
      "createChain"
    ]
  ],
  "play-chain": [
    [
      "playChain"
    ]
  ],
  "stop-chain": [
    [
      "stopChain"
    ]
  ],
  "qh-load-chain-tracks": [
    [
      "qhLoadChainTracks"
    ]
  ],
  "set-chain-track": [
    [
      "setChainTrack"
    ]
  ],
  "add-link": [
    [
      "addLink"
    ]
  ],
  "toggle-output-target": [
    [
      "toggleOutputTarget"
    ]
  ],
  "toggle-shuffle": [
    [
      "toggleShuffle"
    ]
  ],
  "toggle-repeat": [
    [
      "toggleRepeat"
    ]
  ],
  "submit-auth": [
    [
      "submitAuth"
    ]
  ],
  "handle-logout": [
    [
      "handleLogout"
    ]
  ],
  "close-receiver-diagnostics-modal": [
    [
      "closeReceiverDiagnosticsModal"
    ]
  ]
}''')

def main():
    manifest=json.loads((ROOT/'spec/v1/webui-actions.json').read_text())['actions']
    assert not check_static_action_bindings(HTML,JS,manifest)
    assert check_static_action_bindings(HTML.replace('data-qh-click="handle-scan"','data-qh-click="unknown-migration"',1),JS,manifest)
    assert check_static_action_bindings(HTML.replace('data-qh-click="submit-auth"','onclick="submitAuth()"'),JS,manifest)
    assert check_static_action_bindings(HTML,JS.replace("{ handleScan(); }","{ toggleTheme(); }",1),manifest)
    assert not re.search(r'\s(?:onclick|onchange|oninput|onkeydown)=',JS), 'executable template attribute'
    assert not re.search(r'\bfont-size\s*:\s*[\d.]+(?:px|rem)\s*[;}!]',(STATIC/'styles.css').read_text()), 'fixed CSS type size escaped tokens'
    registry=JS[JS.index('// K18: static UI actions,'):]
    targets=sorted({x[0] for calls in EXPECTED.values() for x in calls})
    stubs='window.calls=[];'+''.join('window.'+name+'=(...args)=>calls.push(['+json.dumps(name)+',...args]);' for name in targets)
    with sync_playwright() as p:
        browser=p.chromium.launch(executable_path=os.environ.get('MICHI_CHROMIUM','/usr/bin/chromium'),args=['--no-sandbox'])
        page=browser.new_page();page.set_content(HTML);page.add_script_tag(content=stubs+registry+'\nqhBindStaticActions();qhBindStaticActions();')
        tested=page.evaluate('''expected=>{let n=0;for(const node of document.querySelectorAll('[data-qh-click]')){const key=node.dataset.qhClick;if(!Object.hasOwn(expected,key))continue;calls.length=0;node.dispatchEvent(new Event('click',{bubbles:false,cancelable:true}));if(JSON.stringify(calls)!==JSON.stringify(expected[key]))throw Error(key+' '+JSON.stringify(calls));n++;}return n;}''',EXPECTED)
        assert tested==80,tested
        assert page.evaluate("()=>{const b=document.createElement('button');b.dataset.qhClick='constructor';document.body.append(b);qhBindStaticActions();calls.length=0;b.click();return calls.length===0;}")
        page.close()
        for width,theme in [(390,'dark'),(1440,'light')]:
            page=browser.new_page(viewport={'width':width,'height':850});page.route('**/*',lambda r:r.abort());page.set_content(HTML);page.add_style_tag(content=CSS)
            page.evaluate("Object.defineProperty(window,'localStorage',{value:{getItem:()=>null,setItem:()=>{},removeItem:()=>{}}})");page.add_script_tag(content=JS)
            page.evaluate('''({theme,cat})=>{document.documentElement.dataset.theme=theme;_i18n=cat;AuthSession.state='authenticated';AuthSession.user={username:'fixture'};window.ratings=[];window.rateTrack=(id,n)=>ratings.push([id,n]);window.first={id:'11111111-1111-4111-8111-111111111111',title:'First',rating:2};window.second={id:'22222222-2222-4222-8222-222222222222',title:'Second'};qhOpenTrackDetail(first);window.oldStar=document.querySelectorAll('.star-btn')[2];}''',{'theme':theme,'cat':CATALOG})
            page.locator('.star-btn').nth(2).click();assert page.evaluate('ratings')==[['11111111-1111-4111-8111-111111111111',3]]
            page.evaluate('qhOpenTrackDetail(second);oldStar.click()');assert page.evaluate('ratings.length')==1
            page.locator('.star-btn').nth(4).click();assert page.evaluate('ratings[1]')==['22222222-2222-4222-8222-222222222222',5]
            page.evaluate('''()=>{closeTrackDetailModal();AuthSession.state='anonymous';window.authOpens=0;window.openAuthModal=()=>authOpens++;currentSection='library';document.querySelector('#page-library').classList.remove('hidden');reevaluateCurrentSectionAccess();qhBindStaticActions();}''')
            page.locator('#page-library .auth-required-gate button').click();assert page.evaluate('authOpens')==1
            page.close()
        browser.close()
    print('PASS 80 migrated DOM dispatches; 3 negative validator checks; unknown key inert; 8 dynamic rating/auth assertions; fixed CSS type tokens')
if __name__=='__main__':main()
