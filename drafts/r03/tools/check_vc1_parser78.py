"""VC-1 Advanced Profile progressive envelope against pinned FFprobe.
Synthetic bit-level sequence/entry/PTYPE headers only. Frame macroblock
payloads are opaque fixtures, not a normative VC-1 decoder corpus.
"""
import argparse,hashlib,json,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(cmd,input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
def bits(fields):
 s=''.join(format(v,'0%db'%n) for v,n in fields)+'1';s+='0'*((-len(s))%8);return int(s,2).to_bytes(len(s)//8,'big')
def nal(t,f):
 b=bits(f);o=bytearray();z=0
 for c in b:
  if z==2 and c<=3:o.append(3);z=0
  o.append(c);z=z+1 if c==0 else 0
 return b'\0\0\1'+bytes([t])+o
def seq(w,h,l,progressive=True):
 return nal(15,[(3,2),(l,3),(1,2),(0,3),(0,5),(0,1),(w//2-1,12),(h//2-1,12),(0,1),(0 if progressive else 1,1),(0,1),(0,1),(1,1),(0,1),(0,1),(0,1)])
def entry():
 return nal(14,[(0,1),(1,1),(0,1),(0,1),(0,1),(1,1),(0,1),(0,2),(0,1),(0,1),(0,2),(0,1),(0,1),(0,1)])
def frame(t,num):
 prefix=((0,1),(2,2),(6,3),(14,4),(15,4))[t]
 if t==3:return b"\0\0\1\x0d\xe8\x22\x33\x44\x55\x80"
 # Variable opaque payload avoids accidental startcodes. This is not a
 # compressed picture sample and FFmpeg's decoder is not invoked as oracle.
 body=[(8,5)]+[(0 if (i+num)%7<3 else (0x88+i*9+num)%256,8) for i in range(24+num%11)]
 return nal(13,[prefix]+body if t!=4 else [prefix])
eos=b'\0\0\1\x0a'
cases=[];reject=[]
def compare(w,h,lev,label,units,types):
 wire=b''.join(units);q=json.loads(run([a.ffprobe,'-v','error','-f','vc1','-show_packets','-show_streams','-show_entries','packet=size,flags,data_hash:stream=profile,width,height','-show_data_hash','SHA256','-of','json','pipe:0'],wire))
 st=q['streams'][0];assert (st['profile'],st['width'],st['height'])==('Advanced',w,h),(label,st)
 assert len(q['packets'])==len(units),(label,len(q['packets']),len(units))
 expected=b''
 for p,v,t in zip(q['packets'],units,types):
  assert (int(p['size']),p['flags'],p['data_hash'])==(len(v),'K__' if t in (2,3) else '___','SHA256:'+sha(v)),(label,p,t)
  expected+=struct.pack('<IIIBB',len(v),w,h,lev,t)+v
 for n in (1,2,3,4,7,128,65536):
  got=run([a.candidate,'vc1-parse78',str(n)],wire);assert got==expected,(w,h,label,n)
  cases.append([w,h,lev,label,n,len(units),sha(got)])
for w,h,l in ((64,48,0),(128,96,1),(320,240,2),(720,576,3),(1920,1080,4)):
 pre=seq(w,h,l)+entry()
 for label,types in [('IP',[2,0,0]),('all-types',[2,0,1,4,0]),('repeated',[2,0,2,0,1,4])]:
  units=[(pre if i==0 or (label=='repeated' and i==2) else b'')+frame(t,i)for i,t in enumerate(types)]
  compare(w,h,l,label,units,types)
  u=units.copy();u[-1]+=eos;compare(w,h,l,label+'-eos',u,types)
s=seq(64,48,0);e=entry();i=frame(2,0);p0=frame(0,1)
for label,wire in [('empty',b''),('magic',b'\1'+s+e+i),('no-sequence',e+i),('no-entry',s+i),('no-frame',s+e),('first-P',s+e+p0),('BI',s+e+i+frame(3,0)),('truncated-prefix',s+e+i+b'\0\0\1'),('truncated-header',s[:7]),('empty-frame',s+e+b'\0\0\1\x0d'),('geometry-change',s+e+i+seq(128,96,0)+e+i),('interlaced',seq(64,48,0,False)+e+i),('unknown-unit',s+e+i+b'\0\0\1\x0b\x80'),('eos-body',s+e+i+eos+b'x'),('eos-follow',s+e+i+eos+p0),('missing-escape',s+e+b'\0\0\1\x0d\xc8\0\0\2\x80'),('entry-repeat',s+e+e+i)]:
 for n in (1,3,65536):
  r=subprocess.run([a.candidate,'vc1-parse78',str(n)],input=wire,capture_output=True,timeout=10);assert r.returncode and not r.stdout,(label,n);reject.append([label,n])
print(json.dumps(dict(profile='VC-1 Advanced progressive Annex-B structural AU, fixed coded geometry and closed entry, I key, P/B/skipped; BI unsupported, optional final EOS; no genuine macroblock payload decode or interlaced/field/slice NALs',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
