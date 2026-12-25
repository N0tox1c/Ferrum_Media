"""TrueHD core extraction against pinned FFmpeg9.1. Real 1/2-substream
FFmpeg encodes; synthetic 3/4-substream directory augmentation uses opaque
technical data. No actual Atmos/object or extended-stream decoder claim."""
import argparse,hashlib,json,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(cmd,input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
def crc(x):
 r=0
 for b in x[:-2]:
  r^=b<<8
  for _ in range(8):r=((r<<1)^(0x002d if r&0x8000 else 0))&65535
 return r^int.from_bytes(x[-2:],'big')
def units(b):
 out=[]
 while b:
  n=(int.from_bytes(b[:2],'big')&4095)*2;assert n>=8 and n<=len(b)
  out.append(b[:n]);b=b[n:]
 return out
def parity(b,at,n):
 v=0
 for x in b[:4]+b[at:at+n*2]:v^=x^(x>>4)
 return v&15
def repair(f,at,n):
 f=bytearray(f)
 if at==32:
  f[20]=(f[20]&15)|n<<4;f[30:32]=crc(f[4:30]).to_bytes(2,'big')
 f[:2]=(len(f)//2).to_bytes(2,'big');f[0]|=(15^parity(f,at,n))<<4
 return bytes(f)
def add(b,target):
 out=[];expected=[]
 for i,p in enumerate(units(b)):
  major=p[4:8]==b'\xf8\x72\x6f\xba';at=32 if major else 4
  if major:assert p[20]>>4==2
  v=int.from_bytes(p[at+2:at+4],'big');high=v&0xf000;last=v&4095
  chunks=[bytes([0x11+i%13,0x22,0x33,0x44]),bytes([0x55,0x66+i%13])]
  d3=(high|last+len(chunks[0])//2).to_bytes(2,'big')
  core=repair(p[:at+4]+d3+p[at+4:]+chunks[0],at,3);expected.append(core)
  if target==3:out.append(core)
  else:
   d4=(high|last+sum(map(len,chunks))//2).to_bytes(2,'big')
   out.append(repair(p[:at+4]+d3+d4+p[at+4:]+b''.join(chunks),at,4))
 return b''.join(out),b''.join(expected)
cases=[];reject=[];saved=[]
for rate in (44100,48000,96000):
 for ch in (1,2,6):
  for src in (f'anoisesrc=r={rate}:d=0.05:seed=80',f'sine=r={rate}:frequency=981:d=0.075'):
   b=run([a.ffmpeg,'-v','error','-f','lavfi','-i',src,'-ac',str(ch),'-strict','experimental','-c:a','truehd','-f','truehd','pipe:1'])
   ps=units(b);assert ps and ps[0][4:8]==b'\xf8\x72\x6f\xba';n=ps[0][20]>>4;assert n==(2 if ch==6 else 1)
   pcm=run([a.ffmpeg,'-v','error','-xerror','-f','truehd','-i','pipe:0','-f','s32le','pipe:1'],b);assert len(pcm)>0
   streams=[('real',b,b)]
   if ch==6:
    for target in (3,4):
     raw,exp=add(b,target);streams.append((str(target),raw,exp))
   for label,raw,exp in streams:
    ref=run([a.ffmpeg,'-v','error','-f','truehd','-i','pipe:0','-map','0:a','-c','copy','-bsf:a','truehd_core','-f','data','pipe:1'],raw)
    assert ref==exp,(rate,ch,label,len(ref),len(exp))
    got=run([a.candidate,'truehd-core80'],raw);assert got==ref
    for v in units(got):
     at=32 if v[4:8]==b'\xf8\x72\x6f\xba' else 4
     if at==32:count=v[20]>>4;assert crc(v[4:30])==int.from_bytes(v[30:32],'big')
     assert parity(v,at,count)==15
    cases.append([rate,ch,src,label,len(ps),len(got),sha(got)])
    if label=='4':saved.append(raw)
b=saved[0];ps=units(b);p0=ps[0];p1=ps[1]
def change(b,o,v):return b[:o]+v+b[o+len(v):]
for label,v in [('empty',b''),('truncated',b[:-1]),('tail',b+b'x'),('minor-first',p1),('size-zero',change(p0,0,b'\0\0')),('wrong-sync',change(p0,7,b'\xbb')),('crc',change(p0,30,bytes([p0[30]^1]))),('parity',change(p0,0,bytes([p0[0]^0x10]))),('extra-directory',change(p0,32,bytes([p0[32]|0x80]))),('pointer-zero',change(p0,32,b'\x20\0')),('pointer-large',change(p0,38,b'\x2f\xff')),('major-change',b+saved[-1])]:
 r=subprocess.run([a.candidate,'truehd-core80'],input=v,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append(label)
print(json.dumps(dict(profile='TrueHD FBA fixed major sync, 1..4 substream directory, 4th substream stripping with major CRC/frame word count/check nibble; real 1/2 pass-through, synthetic 3/4 opaque extension only; no Atmos or enhanced decode',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
