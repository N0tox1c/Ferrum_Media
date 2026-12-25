#!/usr/bin/env python3
"""Independent libvpx VP8 hidden-ALTREF decode and native encoder interop."""
import argparse,hashlib,json,struct,subprocess,tempfile
from pathlib import Path
from check_h264_sequence11 import sample
p=argparse.ArgumentParser(description=__doc__)
for n in ('candidate','ffmpeg','ffprobe','producer','candidate-sha','ffmpeg-sha','ffprobe-sha','producer-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha),(a.producer,a.producer_sha)]:assert sha(Path(v).read_bytes())==h
def run(c,b=b'',ok=True):
 r=subprocess.run(list(map(str,c)),input=b,capture_output=True,timeout=240)
 if ok:assert r.returncode==0,(c,r.stderr.decode(errors='replace'))
 else:assert r.returncode>0 and not r.stdout,(c,r.returncode)
 return r.stdout
for b,n in ((a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')):assert run([b,'-version']).startswith((n+' version 9.1 ').encode())
def ivfpack(ps,w,h):return struct.pack('<4sHH4sHHIIII',b'DKIF',0,32,b'VP80',w,h,25,1,len(ps),0)+b''.join(struct.pack('<IQ',len(d),i)+d for i,d in enumerate(ps))
def ivfunpack(ivf):
 assert ivf[:4]==b'DKIF' and ivf[8:12]==b'VP80'
 off=32;ps=[]
 while off<len(ivf):
  n,t=struct.unpack_from('<IQ',ivf,off);off+=12;d=ivf[off:off+n];off+=n;assert len(d)==n>0;ps.append(d)
 assert off==len(ivf)
 return ps
def pack(records):return b''.join(struct.pack('>BqI',flag,t,len(d))+d for flag,t,d in records)
cases=[];rejects=[]
def verify(w,h,n,ps,ivf,label):
 rec=[];shown=0;hidden=[];keys=[]
 for i,d in enumerate(ps):
  assert d[0]&14==0
  key=d[0]&1==0;show=bool(d[0]&16);rec.append((int(key)+2*int(show),shown-7 if show else 0,d));shown+=int(show)
  if not show:hidden.append(i)
  if key:keys.append(i)
 assert shown==n and hidden and keys[0]==0
 meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-of','json','-f','ivf','-i','pipe:0'],ivf));s,=meta['streams'];assert (s['width'],s['height'],s['pix_fmt'])==(w,h,'yuv420p') and len(meta['packets'])==len(ps)
 ref=run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','ivf','-i','pipe:0','-pix_fmt','yuv420p','-fps_mode','passthrough','-f','rawvideo','-threads','1','pipe:1'],ivf)
 def decode(records,ok=True):return run([a.candidate,'vp8-altref-decode63',w,h,len(records)],pack(records),ok)
 got=decode(rec);z=w*h*3//2;assert len(got)==n*(8+z) and len(ref)==n*z
 frames=[got[i:i+8+z] for i in range(0,len(got),8+z)]
 assert [struct.unpack_from('>q',f)[0]for f in frames]==list(range(-7,n-7)) and b''.join(f[8:]for f in frames)==ref,('independent mismatch',label,w,h,n)
 i=hidden[0];fl,pt,d=rec[i];assert fl==0 and 0<i<len(rec)-1
 for name,neg in [('leading-hidden',rec[i:]),('trailing-hidden',rec[:i+1]),('hidden-time',rec[:i]+[(fl,1,d)]+rec[i+1:]),('hidden-as-shown',rec[:i]+[(2,rec[i+1][1],d)]+rec[i+1:]),('hidden-duplicate',rec[:i]+[rec[i]]+rec[i:]),('pts-gap',rec[:i+1]+[(rec[i+1][0],rec[i+1][1]+1,rec[i+1][2])]+rec[i+2:]),('key-bit',[(2,rec[0][1],rec[0][2])]+rec[1:]),('false-hidden-refresh-last',rec[:i]+[(0,0,bytes([rec[i+1][2][0]&~16])+rec[i+1][2][1:])]+rec[i+1:]),('truncated-au',rec[:i]+[(fl,pt,d[:3])]+rec[i+1:])]:
  decode(neg,False);rejects.append(label+':'+name)
 cases.append(dict(source=label,shape=[w,h],frames=n,hidden_packets=hidden,key_packets=keys,raw_bytes=len(ref),oracle_sha=sha(ref),ivf_sha=sha(ivf)))
for w,h,n,g in [(64,64,28,28),(128,96,28,28),(162,98,48,48),(320,240,40,40)]:
 with tempfile.TemporaryDirectory() as td:
  src=['-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate=25','-frames:v',n]
  opt=['-c:v','libvpx','-threads','1','-deadline','good','-cpu-used','0','-b:v','150k','-g',g,'-keyint_min',g,'-lag-in-frames','16','-auto-alt-ref','1','-passlogfile',str(Path(td)/'log')]
  run([a.producer,'-v','error',*src,*opt,'-pass','1','-f','null','-'])
  ivf=run([a.producer,'-v','error',*src,*opt,'-pass','2','-f','ivf','pipe:1'])
 verify(w,h,n,ivfunpack(ivf),ivf,'libvpx-'+str(w)+'x'+str(h))
for w,h,n in [(32,32,7),(128,96,12)]:
 raw=b''.join(sample(w,h,i)for i in range(n));data=run([a.candidate,'vp8-altref-encode62',w,h,n],raw);ps=[]
 while data:
  size,=struct.unpack_from('>I',data);d=data[4:4+size];data=data[4+size:];assert len(d)==size>0;ps.append(d)
 verify(w,h,n,ps,ivfpack(ps,w,h),'native-'+str(w)+'x'+str(h))
 if n==7:verify(w,h,n*2,ps+ps,ivfpack(ps+ps,w,h),'native-multi-key-'+str(w)+'x'+str(h))
print(json.dumps(dict(profile='VP8 version0 real hidden ALTREF decode, caller-owned display clock',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,producer=a.producer_sha,cases=cases,rejected=rejects)))
