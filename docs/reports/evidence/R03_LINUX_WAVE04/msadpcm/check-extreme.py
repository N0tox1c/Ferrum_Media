from oracle import *
import json,sys
w=Path(__file__).parent;rust=w/'target/debug/fm-codec-fixture';cases=[]
codes=[8]*5+[0]*80+[1,15]*20+[0]
def check(name,pred,delta,last,older,codes):
  v=list(codes)
  if len(v)%2:v+=[0]
  b=struct.pack('<BHhh',pred,delta,last,older)+bytes(x*16+y for x,y in zip(v[::2],v[1::2]))
  ref=read(b,1);actual=run([rust,'decode','adpcm_ms',8000,1],b)
  assert actual==ref
  cases.append({'case':name,'frames':len(ref)//2,'pcm_sha256':hashlib.sha256(ref).hexdigest()})
check('reviewer',0,32767,800,-500,codes)
for n,p in enumerate(json.loads((w/'bound.json').read_text())['cases']):
  check('neighbor-'+str(n),2,32767,0,0,[int(x,16) for x in p['path']]+[1])
r={'result':'PASS','driver_sha':hashlib.sha256(rust.read_bytes()).hexdigest(),'reference_sha':hashlib.sha256(R.read_bytes()).hexdigest(),'cases':cases}
(w/'extreme-regression.json').write_text(json.dumps(r,indent=2));print(r)
