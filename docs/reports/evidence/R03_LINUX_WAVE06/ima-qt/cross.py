import hashlib, json, math, random, struct, subprocess, sys
from pathlib import Path
w=Path(__file__).resolve().parent
ff=(w.parent/'ferrum-qualification-downloads/reference-rebuilt/ffmpeg').resolve()
native=w/'target/debug/ima-qt-check'
def sha(b):return hashlib.sha256(b).hexdigest()
assert sha(ff.read_bytes())=='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
def run(cmd,b=b''):return subprocess.run([str(x) for x in cmd],input=b,check=True,capture_output=True,timeout=30).stdout
f=[ff,'-v','error','-nostdin'];v=run([ff,'-version']).decode().splitlines()[0];assert v.startswith('ffmpeg version 9.1 ')
def wrap(b,ch):return b'caff\0\1\0\0desc'+struct.pack('>Qd4sIIIII',32,8000.,b'ima4',0,34*ch,64,ch,0)+b'data'+struct.pack('>QI',len(b)+4,0)+b
def payload(b):
 assert b[:8]==b'caff\0\1\0\0'
 p=8
 while p<len(b):
  n=struct.unpack_from('>Q',b,p+4)[0]
  if b[p:p+4]==b'data':
   assert n>=4 and p+12+n<=len(b) and b[p+12:p+16]==bytes(4)
   return b[p+16:p+12+n]
  p+=n+12
 raise RuntimeError('missing data')
def compare(c,atoms):
 a=run([native,'decode',c],atoms);b=run(f+['-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:'],wrap(atoms,c))
 assert a==b,(c,len(a),next((i for i in range(len(a)) if a[i]!=b[i]),None))
 return a
rows=[]
for ch in (1,2):
 for name,n in [('silence',3),('ramp-sine',9),('noise',15),('extremes',8)]:
  rng=random.Random(38491+ch)
  src=[0 if name=='silence' else round(27000*math.sin(t*0.056+c*.9)) if name=='ramp-sine' else rng.randrange(-32768,32768) if name=='noise' else [32767,-32768][(t//7+c)%2] for t in range(n*64) for c in range(ch)]
  raw=struct.pack('<'+'h'*len(src),*src)
  enc=run([native,'encode',ch],raw)
  assert len(enc)==n*34*ch
  pcm=compare(ch,enc)
  file=w/'test-output.caf'
  run(f+['-y','-f','s16le','-ar',8000,'-ac',ch,'-i','pipe:','-c:a','adpcm_ima_qt','-f','caf',file],raw)
  ref=payload(file.read_bytes());assert len(ref)==len(enc)
  pcm2=compare(ch,ref)
  assert len(pcm)==len(pcm2)==len(raw)
  vals=struct.unpack('<'+'h'*len(src),pcm)
  rms=(sum((a-b)**2 for a,b in zip(vals,src))/len(src))**.5
  rows.append({'test':name,'channels':ch,'blocks':n,'samples_count':len(vals),'native_reconstruction':sha(pcm),'reference_reconstruction':sha(pcm2),'native_encoder_rms_lsb':round(rms,4)})
 for name in ['idx-sweep','carry-both-signs-and-boundary']:
  atoms=bytearray();rng=random.Random(887)
  if name=='idx-sweep':
   for idx in range(89):
    for c in range(ch):atoms+=struct.pack('>H',(rng.randrange(512)<<7)|idx)+bytes(rng.randrange(256) for _ in range(32))
  else:
   for header,nibble in [(0,0x11),(128,0),(0,0x99),(0xff80,0),(0,0x21),(256,0),(1,0x12),(0x7f80|88,0x77),(0x8000|88,0xff)]:
    for c in range(ch):atoms+=struct.pack('>H',header)+bytes([nibble])*32
  pcm=compare(ch,bytes(atoms));rows.append({'test':name,'channels':ch,'blocks':len(atoms)//(34*ch),'samples_count':len(pcm)//2,'pcm_sha256':sha(pcm)})
print(json.dumps({'ffmpeg':v,'ffmpeg_sha256':sha(ff.read_bytes()),'driver_sha256':sha(native.read_bytes()),'module_sha256':sha((w.parent/'ferrum-media/drafts/r03/src/ima_qt.rs').read_bytes()),'result':'PASS','rows':rows},indent=2))
