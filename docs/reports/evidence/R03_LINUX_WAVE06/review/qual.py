from pathlib import Path
import subprocess,json,re,hashlib,sys
def sha(f):return hashlib.sha256(f.read_bytes()).hexdigest()
root=Path('ferrum-media').resolve();e=root/'docs/reports/evidence/R03_LINUX_WAVE06';o=Path(Path('wave06-out.txt').read_text().strip());d=Path(Path('review06-out.txt').read_text().strip())
mf=e/'sources.final.sha256'
lines=mf.read_text().splitlines()
for l in lines:
 h,f=l.split(maxsplit=1);assert sha(root/f.strip())==h,f
res={'source_manifest_sha256':sha(mf),'sources':len(lines),'profile':{}}
for prof in ['debug','release']:
 fm=o/'target'/prof/'fm-codec-fixture'
 unit=[p for p in (o/'target'/prof/'deps').glob('fm_r03_draft-*') if p.is_file() and not p.suffix];assert len(unit)==1,unit
 def run(a,**kw):return subprocess.check_output(a,timeout=60,**kw)
 out=run([unit[0],'--test-threads=2']).decode();(d/(prof+'-independent-tests.log')).write_text(out)
 passed=set(re.findall(r'^test (.+?) \.\.\. ok$',out,re.M))
 logs=(e/('final-'+prof+'-test.log')).read_text();lp=set(re.findall(r'^test (.+?) \.\.\. ok$',logs,re.M))
 assert passed==lp and len(lp)>144,(len(passed),len(lp))
 listed=run([unit[0],'--list']).decode();assert {l[:-6] for l in listed.splitlines() if l.endswith(': test')}==passed
 assert all(int(x.read_text())==0 for x in e.glob('final-'+prof+'-*.exit'))
 reports=sorted(e.glob('final-'+prof+'-wave*.json'));assert len(reports)==6
 n=[]
 for p in reports:
  j=json.loads(p.read_bytes());n.append(j['passed']);assert j.get('result','PASS')=='PASS' and j.get('total',j['passed'])==j['passed']
  assert j['binary_sha256']['candidate']==sha(fm)
  rows=j.get('cases',j.get('checks')); assert len(rows)==j['passed'] and all(c['result']=='PASS' for c in rows),p
  if prof=='release':
   a=json.loads((e/p.name.replace('release','debug')).read_text()); assert a.get('cases',a.get('checks'))==rows,p
 assert n[:5]==[21,42,12,10,13]
 out_ex=run(['python3',str(d/'extra.py'),str(d),str(fm)]);(d/(prof+'-extra.json')).write_bytes(out_ex)
 m=[]
 for codec,raw in [('mov_text',b'x'*65535),('webvtt',b'&'*36000)]:
  enc=run([fm,'subtitle-encode',codec,'11','76'],input=raw);dec=run([fm,'subtitle-decode',codec,'11','76'],input=enc);assert dec==raw
  m.append([codec,len(raw),len(enc)])
 res['profile'][prof]={'tests':len(passed),'passes':n,'sha':sha(fm),'extra_alac_pcm_bytes':sum(x['pcm_bytes'] for x in json.loads(out_ex)),'limits':m}
print(json.dumps(res,indent=2))
