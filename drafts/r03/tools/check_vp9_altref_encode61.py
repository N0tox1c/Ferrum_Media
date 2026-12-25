#!/usr/bin/env python3
"""Native VP9 group4 ALTREF: one hidden/ref plus show-existing and exact oracle cross-decode."""
import argparse,hashlib,json,math,struct,subprocess
from pathlib import Path
from check_h264_sequence11 import sample
p=argparse.ArgumentParser(description=__doc__)
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
def run(c,b=b'',ok=True):
 r=subprocess.run(list(map(str,c)),input=b,capture_output=True,timeout=240)
 if ok:assert r.returncode==0,(c,r.stderr.decode(errors='replace'))
 else:assert r.returncode>0 and not r.stdout,(c,r.returncode)
 return r.stdout
for b,n in ((a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')):assert run([b,'-version']).startswith((n+' version 9.1 ').encode())
def split(d):
 m=d[-1]
 if m&224!=192:return [d]
 n=(m&7)+1;mag=((m>>3)&3)+1;ix=2+n*mag
 if len(d)<ix or d[-ix]!=m:return [d]
 sizes=[int.from_bytes(d[-ix+1+i*mag:-ix+1+(i+1)*mag],'little')for i in range(n)]
 assert sum(sizes)==len(d)-ix and min(sizes)>0
 off=0;out=[]
 for k in sizes:out.append(d[off:off+k]);off+=k
 return out
cases=[];rejected=[]
for w,h,n,static in [(16,16,4,True),(32,32,5,False),(64,48,6,False),(64,64,7,False),(96,64,8,False),(128,96,12,False),(128,128,16,False)]:
 z=w*h*3//2;raw=b''.join(bytes([128])*z if static else sample(w,h,i)for i in range(n))
 buf=run([a.candidate,'vp9-altref-encode61',w,h,n],raw);off=0;packets=[];hidden=[];show=[];keys=[]
 while off<len(buf):
  size,=struct.unpack_from('>I',buf,off);off+=4;d=buf[off:off+size];off+=size;assert len(d)==size and 0<size<=524288
  parts=split(d);assert len(parts)in (1,2)
  i=len(packets)
  if len(parts)==2:assert parts[0][0]&0x0e==0x04 and parts[1][0]&0x0e==0x06;hidden.append(i)
  elif d[0]&8:assert len(d)==1;show.append(i)
  elif d[0]&4==0:keys.append(i)
  packets.append(d)
 assert off==len(buf) and len(packets)==n and keys==[0]
 groups=[min(4,n-i)for i in range(0,n,4)]
 expected_hidden=[i+int(i==0)for i in range(0,n,4)if min(4,n-i)>=3]
 expected_show=[i+min(4,n-i)-1 for i in range(0,n,4)if min(4,n-i)>=3]
 assert hidden==expected_hidden and show==expected_show,(hidden,show)
 ivf=struct.pack('<4sHH4sHHIIII',b'DKIF',0,32,b'VP90',w,h,25,1,n,0)+b''.join(struct.pack('<IQ',len(d),i)+d for i,d in enumerate(packets))
 meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-of','json','-f','ivf','-i','pipe:0'],ivf));s,=meta['streams'];assert (s['profile'],s['width'],s['height'],s['pix_fmt'])==('Profile 0',w,h,'yuv420p')
 assert [int(p['pts'])for p in meta['packets']]==list(range(n))
 ref=run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','ivf','-i','pipe:0','-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:1'],ivf)
 got=run([a.candidate,'vp9-temporal-decode',w,h,n],buf);assert got==ref and len(ref)==len(raw),('oracle mismatch',w,h,n,len(ref),len(got))
 peak=0;rms=0
 for i in range(n):
  off=i*z
  for k in (w*h,w*h//4,w*h//4):
   e=[abs(x-y)for x,y in zip(raw[off:off+k],ref[off:off+k])];peak=max(peak,max(e));rms=max(rms,math.sqrt(sum(i*i for i in e)/k));off+=k
 assert peak<=32 and rms<=6,(w,h,n,peak,rms)
 if static:assert ref==raw
 cases.append(dict(shape=[w,h],frames=n,groups=groups,hidden_packets=hidden,show_existing_packets=show,raw_bytes=len(ref),peak=peak,plane_rms=rms,native_exact=True,ivf_sha256=sha(ivf),oracle_sha256=sha(ref)))
for label,w,h,n,data in [('unaligned',34,32,4,bytes(34*32*6)),('over-shape',136,16,4,bytes(136*16*6)),('zero',16,16,0,b''),('partial-only',16,16,3,bytes(384*3)),('over-count',16,16,17,bytes(384*17)),('short',32,32,4,bytes(32*32*6-1)),('trailing',32,32,4,bytes(32*32*6+1))]:
 run([a.candidate,'vp9-altref-encode61',w,h,n],data,False);rejected.append(label)
print(json.dumps(dict(profile='VP9 Profile0 lag4 forced ALTREF, single closed GOP, 25fps',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected)))
