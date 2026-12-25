#!/usr/bin/env python3
"""Native VP8 hidden alternate-reference separate packets with exact FFmpeg9.1 decode."""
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
cases=[];rejected=[];proof=0
for w,h,n,static in [(16,16,4,True),(32,32,5,False),(64,48,6,False),(64,64,7,False),(96,64,8,False),(128,96,12,False),(128,128,16,False)]:
 z=w*h*3//2;raw=b''.join(bytes([128])*z if static else sample(w,h,i)for i in range(n))
 buf=run([a.candidate,'vp8-altref-encode62',w,h,n],raw);off=0;packets=[];hidden=[];shown=[];keys=[]
 while off<len(buf):
  size,=struct.unpack_from('>I',buf,off);off+=4;d=buf[off:off+size];off+=size;assert len(d)==size and 0<size<=524288
  i=len(packets);tag=int.from_bytes(d[:3],'little');assert tag&14==0
  if tag&16:shown.append(i)
  else:hidden.append(i)
  if tag&1==0:keys.append(i)
  packets.append(d)
 assert off==len(buf) and len(shown)==n and keys==[0]
 groups=[min(4,n-i)for i in range(0,n,4)];expected=[];i=0
 for gi,g in enumerate(groups):
  if g>=2:expected.append(i+int(gi==0));i+=1
  i+=g
 assert hidden==expected and len(packets)==n+len(hidden),(hidden,expected)
 # IVF can store the hidden packet in decode order, with same harness clock
 # as the next visible picture. This is a test-container clock, not a guessed
 # native packet PTS (the SDK intentionally leaves hidden timestamps absent).
 idx=0;records=[]
 for i,d in enumerate(packets):
  records.append(struct.pack('<IQ',len(d),idx)+d)
  idx+=int(i in shown)
 ivf=struct.pack('<4sHH4sHHIIII',b'DKIF',0,32,b'VP80',w,h,25,1,len(packets),0)+b''.join(records)
 meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-of','json','-f','ivf','-i','pipe:0'],ivf));s,=meta['streams'];assert (s['width'],s['height'],s['pix_fmt'])==(w,h,'yuv420p')
 assert len(meta['packets'])==len(packets)
 ref=run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','ivf','-i','pipe:0','-pix_fmt','yuv420p','-fps_mode','passthrough','-f','rawvideo','-threads','1','pipe:1'],ivf)
 got=run([a.candidate,'vp8-altref-reconstruct62',w,h,n],buf);assert got==ref and len(ref)==len(raw),('oracle mismatch',w,h,n,len(ref),len(got))
 peak=0;rms=0
 for i in range(n):
  off=i*z
  for k in (w*h,w*h//4,w*h//4):
   e=[abs(x-y)for x,y in zip(raw[off:off+k],ref[off:off+k])];peak=max(peak,max(e));rms=max(rms,math.sqrt(sum(i*i for i in e)/k));off+=k
 assert peak<=32 and rms<=6,(w,h,n,peak,rms)
 if static:assert ref==raw
 # Removing or toggling the invisible anchor must fail the bounded reconstruction profile.
 def pack(ps):return b''.join(struct.pack('>I',len(p))+p for p in ps)
 bad=pack(packets[:hidden[0]]+packets[hidden[0]+1:]);run([a.candidate,'vp8-altref-reconstruct62',w,h,n],bad,False);rejected.append('missing-hidden-'+str(w)+'x'+str(h))
  # Independent effect of hidden reference: decoding after removing all
 # anchors must either fail or change shown pixels for at least one case.
 stripped=struct.pack('<4sHH4sHHIIII',b'DKIF',0,32,b'VP80',w,h,25,1,n,0)+b''.join(struct.pack('<IQ',len(p),i)+p for i,p in enumerate(packets[j]for j in shown))
 alt=subprocess.run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','ivf','-i','pipe:0','-pix_fmt','yuv420p','-fps_mode','passthrough','-f','rawvideo','-threads','1','pipe:1'],input=stripped,capture_output=True,timeout=240)
 effect=alt.returncode!=0 or alt.stdout!=ref;proof+=int(effect)
 cases.append(dict(altref_effect_observed=effect,shape=[w,h],frames=n,groups=groups,hidden_packets=hidden,raw_bytes=len(ref),peak=peak,plane_rms=rms,native_exact=True,ivf_sha256=sha(ivf),oracle_sha256=sha(ref)))
for label,w,h,n,data in [('unaligned',34,32,4,bytes(34*32*6)),('over-shape',136,16,4,bytes(136*16*6)),('zero',16,16,0,b''),('partial-only',16,16,3,bytes(384*3)),('over-count',16,16,17,bytes(384*17)),('short',32,32,4,bytes(32*32*6-1)),('trailing',32,32,4,bytes(32*32*6+1))]:
 run([a.candidate,'vp8-altref-encode62',w,h,n],data,False);rejected.append(label)
assert proof>0, "no observed independent hidden-anchor effect"
print(json.dumps(dict(profile='VP8 version0 lag4 invisible ALTREF, single closed GOP, 25fps displayed clock',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected)))
