"""JPEG XS finite marker-envelope framing vs pinned FFprobe. Synthetic
PIH/CDT/WGT/SLH/EOC units and opaque marker-free slice data: no entropy."""
import argparse,hashlib,json,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(cmd,input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
def marker(t,v):return bytes([255,t])+struct.pack('>H',len(v)+2)+v
def frame(w,h,c,s,comment):
 pi=struct.pack('>IHHHHHHBBBBBBBB',0,0x1500,0x2000,w,h,w,16,c,4,8,0,0,0,0,0)
 b=b'\xff\x10'+marker(0x12,pi)+marker(0x13,b'\x08\x11'*c)+marker(0x14,b'\0\0')
 if comment:b+=marker(0x15,b'\0\0synthetic JXS')
 for i in range(s):b+=marker(0x20,struct.pack('>H',i))+bytes((i*37+j*19)%255 for j in range(16+i))
 b+=b'\xff\x11';return b[:6]+struct.pack('>I',len(b))+b[10:]
cases=[];reject=[]
for w,h in ((640,480),(1280,720),(1920,1080),(3840,2160)):
 for c in (1,3,4):
  for s in (1,3,8):
   seq=[frame(w,h,c,s,v)for v in(False,True)];wire=b''.join(seq)
   q=json.loads(run([a.ffprobe,'-v','error','-f','jpegxs_pipe','-show_packets','-show_entries','packet=size,flags,data_hash','-show_data_hash','SHA256','-of','json','pipe:0'],wire))
   assert [(int(p['size']),p['flags'],p['data_hash'])for p in q['packets']]==[(len(v),'K__','SHA256:'+sha(v))for v in seq]
   expected=b''.join(struct.pack('<IHHBH',len(v),w,h,c,s)+v for v in seq)
   for n in (1,3,9,10,128,65536):
    got=run([a.candidate,'jpegxs-parse80',str(n)],wire);assert got==expected
    cases.append([w,h,c,s,n,sha(got)])
b=frame(1920,1080,3,3,True);sl=b.index(b'\xff\x20')
def change(o,v):return b[:o]+v+b[o+len(v):]
for label,v in [('empty',b''),('truncated',b[:-1]),('tail',b+b'x'),('SOC',change(1,b'\x12')),('PIH',change(3,b'\x13')),('PIH-length',change(5,b'\x18')),('Lcod-zero',change(6,bytes(4))),('Lcod-long',change(6,struct.pack('>I',len(b)+1))),('width-zero',change(14,bytes(2))),('components',change(22,b'\0')),('CDT',change(33,b'\x14')),('SLH-index',change(sl+5,b'\1')),('slice-marker',change(sl+6,b'\xff')),('EOC',b[:-1]+b'\x12')]:
 for n in (1,9,65536):
  r=subprocess.run([a.candidate,'jpegxs-parse80',str(n)],input=v,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append([label,n])
print(json.dumps(dict(profile='JPEG XS finite SOC/PIH declared extent, CDT/WGT/COM, sequential SLH and EOC, marker-free opaque synthetic slice envelope; no precinct, entropy, decoder or full PIH profile claim',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
