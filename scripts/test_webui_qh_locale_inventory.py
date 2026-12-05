"""Static UI inventory gate: reject new unlabeled human copy, catalog drift and destructive i18n wrappers.
Dynamic API metadata/diagnostic content is not treated as authored text. Browser suites exercise dynamic paths.
"""
from html.parser import HTMLParser
from pathlib import Path
import json,re,hashlib
STATIC=Path(__file__).resolve().parents[1]/'crates/michi-api/static'
LANGS=('en','es','pt','de','fr','it','ru','zh','ja')
# Product names, language autonyms, format/protocol names, rates, technical examples only.
TEXT={'Michi Micro Server','Michi','Micro Server','ID','API','v1','English','Español','Português','Deutsch','Français','Italiano','Русский','中文','日本語','FLAC','WAV','MP3','AAC','OGG','OPUS','M4A','AIFF','DSF','DFF','Opus 96k','Opus 160k','MP3 192k','MP3 320k','64 kbps','96 kbps','128 kbps','192 kbps','320 kbps','20 Mbps','homeassistant/ / michi/','UUID'}
ATTR={'alt':{'Michi Micro Server'},'placeholder':{'UUID','https://example.com/hook','http://192.168.1.50:9090','admin','••••••••'},'title':set(),'aria-label':set()}
VOID={'area','base','br','col','embed','hr','img','input','link','meta','param','source','track','wbr'}
class Inventory(HTMLParser):
 def __init__(self):super().__init__();self.stack=[];self.keys=set();self.exempt=[];self.errors=[]
 def handle_starttag(self,tag,attrs):
  a=dict(attrs);line=self.getpos()[0]
  for key in ('data-i18n','data-i18n-label','data-i18n-title'):
   if key in a:self.keys.add(a[key])
  for prop,allowed in ATTR.items():
   value=a.get(prop,'');key={'placeholder':'data-i18n','title':'data-i18n-title','aria-label':'data-i18n-label','alt':'data-i18n-alt'}[prop]
   if value and key not in a:
    if value in allowed:self.exempt.append((line,prop,value))
    else:self.errors.append((line,prop,value))
  if self.stack and 'data-i18n' in self.stack[-1][1]:self.errors.append((line,'nested content in translated leaf',tag))
  if tag not in VOID:self.stack.append((tag,a))
 def handle_endtag(self,tag):
  for i in range(len(self.stack)-1,-1,-1):
   if self.stack[i][0]==tag:del self.stack[i:];break
 def handle_data(self,data):
  value=' '.join(data.split());line=self.getpos()[0]
  if not value or not any(c.isalpha() for c in value) or any(tag in ('script','style') or 'data-i18n' in a for tag,a in self.stack):return
  if value in TEXT:self.exempt.append((line,'text',value))
  else:self.errors.append((line,'text',value))
def unique(items):
 d={}
 for k,v in items:assert k not in d,k;d[k]=v
 return d
def main():
 scan=Inventory();scan.feed((STATIC/'index.html').read_text());assert not scan.errors,scan.errors
 cats={l:json.loads((STATIC/'i18n'/f'{l}.json').read_text(),object_pairs_hook=unique) for l in LANGS};base=cats['en'];js=(STATIC/'app.js').read_text()
 schema=json.dumps([[k,sorted(re.findall(r'\{\w+\}',v,flags=re.ASCII))] for k,v in sorted(base.items())],ensure_ascii=False,separators=(',',':'))
 assert hashlib.sha256(schema.encode()).hexdigest()==re.search(r"QH_LOCALE_SCHEMA_SHA256='([0-9a-f]{64})'",js).group(1),'runtime schema fingerprint drift'
 keys=scan.keys|set(re.findall(r'''\b(?:t|qhLocaleKey|qhTrackFallback)\(\s*['"]([\w.]+)['"]''',js))|set(re.findall(r'''\bqh(?:LocaleText|ResultMarkup)\([^\n]*?['"](qh\.[\w.]+)['"]''',js))
 # A literal namespace prefix is used for dynamic, explicitly enumerated lookups.
 prefixes={'qh.service.ha_','qh.settings.scrobble_','qh.device.delivery_','qh.maint.health_'}
 assert all(any(k.startswith(prefix) for k in base) for prefix in prefixes)
 keys={k for k in keys if not k.endswith('.') and k not in prefixes};assert not keys-base.keys(),keys-base.keys()
 # Every authored toast call must have explicit locale provenance. Expressions and names
 # are checked against the fixed catalog; arbitrary literal user metadata is not reverse-translated.
 toast_calls=re.findall(r"\bshowToast\((?:t|qhTrackFallback)\('([\w.]+)'\)(?:\s*,\s*(?:true|false))?(?:\s*,\s*'([\w.]+)')?\)",js)
 assert all(key==bound for key,bound in toast_calls),[(key,bound) for key,bound in toast_calls if key!=bound]
 assert all(key in base for key,_ in toast_calls),'unknown toast key'
 for lang,cat in cats.items():
  assert cat.keys()==base.keys(),lang
  for k,v in cat.items():assert isinstance(v,str) and v.strip() and sorted(re.findall(r'\{\w+\}',v))==sorted(re.findall(r'\{\w+\}',base[k])),(lang,k)
 print(f'PASS static authored UI: {len(scan.keys)} distinct HTML keys, {len(scan.exempt)} documented literal occurrences, {len(keys)} combined static/literal references, {len(base)} keys × {len(cats)} catalogs; no nested translated leaf; {len(toast_calls)} simple toast call sites checked.')
if __name__=='__main__':main()
