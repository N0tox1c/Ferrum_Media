"""AVS1/AVS2 structural Annex-B picture framing vs pinned FFprobe.
Synthetic sequence prefix, start codes, and opaque technical frame/slice
payloads only; this deliberately is not an entropy/decode corpus.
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
def unit(t,f):return b'\0\0\1'+bytes([t])+bits(f)
def seq(codec,w,h,level,progressive=True,profile=0x20,precision=1):
 pre=[(profile,8),(level,8),(int(progressive),1)]
 if codec=='avs2':pre+=[(0,1)]
 return unit(0xb0,pre+[(w,14),(h,14),(1,2),(precision,3),(1,4),(3,4),(0,18),(1,1),(0,12),(0,1),(1,1),(0,18),(0,3)])
def pic(key,i):return unit(0xb3 if key else 0xb6,[(0xffff,16),(1,2),(i,8)]+[(0x55+(j%3),8) for j in range(12+i%7)])
def slice_(i):return b'\0\0\1'+bytes([i%16])+bytes([0x55,0x71,i+9,0x80])
user=b'\0\0\1\xb2ASCII\x80';ext=b'\0\0\1\xb5\x10\x80';eos=b'\0\0\1\xb1'
cases=[];reject=[]
def compare(codec,w,h,lev,label,units,keys):
 wire=b''.join(units);q=json.loads(run([a.ffprobe,'-v','error','-f',codec,'-show_packets','-show_streams','-show_entries','packet=size,flags,data_hash:stream=width,height','-show_data_hash','SHA256','-of','json','pipe:0'],wire))
 st=q['streams'][0];assert (st['width'],st['height'])==(w,h),(codec,label,st)
 assert len(q['packets'])==len(units),(codec,label,len(q['packets']),len(units))
 expected=b''
 for p,v,key in zip(q['packets'],units,keys):
  assert (int(p['size']),p['flags'],p['data_hash'])==(len(v),'K__' if key else '___','SHA256:'+sha(v)),(codec,label,p,key)
  expected+=struct.pack('<IIIBB',len(v),w,h,lev,key)+v
 for n in (1,2,3,4,7,128,65536):
  got=run([a.candidate,'avs-parse79',codec,str(n)],wire);assert got==expected,(codec,w,h,label,n)
  cases.append([codec,w,h,lev,label,n,len(units),sha(got)])
for codec in ('cavsvideo','avs2'):
 for w,h,l in ((64,48,0x10),(128,96,0x20),(320,240,0x30),(720,576,0x40),(1920,1080,0x42)):
  pre=seq(codec,w,h,l)
  for label,keys in [('IP',[1,0,0]),('multiple-I',[1,0,0,1,0]),('repeat',[1,0,1,0,0])]:
   units=[]
   for i,key in enumerate(keys):
    prefix=pre if i==0 or (label=='repeat' and i==2) else b''
    if label=='multiple-I' and i==0:prefix+=user+ext
    body=pic(key,i)+slice_(i)+slice_(i+1)
    if label=='multiple-I' and i==1:body+=user
    units.append(prefix+body)
   compare(codec,w,h,l,label,units,keys)
   seqend=units.copy();seqend[-1]+=eos;compare(codec,w,h,l,label+'-eos',seqend,keys)
 s=seq(codec,64,48,0x10);i=pic(1,0);p0=pic(0,1)
 for label,wire in [('empty',b''),('magic',b'\1'+s+i),('no-sequence',i),('no-picture',s+user),('first-P',s+p0),('truncated-prefix',s+i+b'\0\0\1'),('truncated-header',s[:7]),('empty-picture',s+b'\0\0\1\xb3'),('geometry-change',s+i+seq(codec,128,96,0x10)+i),('interlaced',seq(codec,64,48,0x10,False)+i),('profile',seq(codec,64,48,0x10,profile=0x22)+i),('precision',seq(codec,64,48,0x10,precision=2)+i),('unknown-unit',s+i+b'\0\0\1\xb4\x80'),('eos-body',s+i+eos+b'x'),('eos-follow',s+i+eos+p0),('slice-before-picture',s+slice_(0)+i),('empty-slice',s+i+b'\0\0\1\x00')]:
  for n in (1,3,65536):
   r=subprocess.run([a.candidate,'avs-parse79',codec,str(n)],input=wire,capture_output=True,timeout=10);assert r.returncode and not r.stdout,(codec,label,n);reject.append([codec,label,n])
print(json.dumps(dict(profile='AVS1 JiZhun/CAVS and AVS2 progressive 8-bit 4:2:0 structural AU, fixed coded geometry, I versus PB, slice/user/extension and optional final EOS; opaque synthetic frame payload, no entropy or full header syntax claim',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
