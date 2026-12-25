#!/usr/bin/env python3
"""Native AVC High CABAC closed GOP8 streaming encode; FFmpeg 9.1 independent decode."""
import argparse,hashlib,json,math,struct,subprocess,re
from pathlib import Path
from check_h264_sequence11 import sample, nal_units, Bits
p=argparse.ArgumentParser(description=__doc__)
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
def run(c,b=b'',ok=True,stderr=False):
 r=subprocess.run(list(map(str,c)),input=b,capture_output=True,timeout=240)
 if ok:assert r.returncode==0,(c,r.stderr.decode(errors='replace'))
 else:assert r.returncode>0 and not r.stdout,(c,r.returncode)
 return r.stderr if stderr else r.stdout
for b,n in ((a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')):assert run([b,'-version']).startswith((n+' version 9.1 ').encode())
cases=[];rejected=[]
for w,h,n,static in [(32,32,12,True),(16,16,2,False),(96,64,18,False),(320,240,32,False)]:
 extent=w*h*3//2;raw=b''.join(bytes([128])*extent if static else sample(w,h,i)for i in range(n))
 annex=run([a.candidate,'h264-high-encode55',w,h,n],raw)
 meta=json.loads(run([a.ffprobe,'-v','error','-show_frames','-show_streams','-show_packets','-of','json','-f','h264','-i','pipe:0'],annex));s,=meta['streams'];events=meta['packets_and_frames'];packets=[r for r in events if r['type']=='packet'];frames=[r for r in events if r['type']=='frame'];assert len(packets)==n==len(frames) and (s['profile'],s['width'],s['height'],s['pix_fmt'],s['has_b_frames'])==('High',w,h,'yuv420p',0),s
 assert [(f['pict_type'],f['key_frame'])for f in frames]==[('P' if i%8 else 'I',int(i%8==0))for i in range(n)]
 pos=0;sizes=[];records=[]
 for i,p in enumerate(packets):
  k=int(p['size']);assert int(p['pos'])==pos and k>0 and ('K' in p['flags'])==(i%8==0)
  nus=nal_units(annex[pos:pos+k]);assert [t for t,_ in nus]==([7,8,5] if i%8==0 else [1])
  if i%8==0:
   assert nus[0][1][0]==100;bits=Bits(nus[1][1]);assert bits.ue()==0 and bits.ue()==0 and bits.read(1)==1
  records.append(struct.pack('>I',k)+annex[pos:pos+k]);pos+=k;sizes.append(k)
 assert pos==len(annex)
 ref=run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','h264','-i','pipe:0','-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:1'],annex);assert len(ref)==len(raw)
 got=run([a.candidate,'h264-sequence-decode',w,h,n],b''.join(records));assert got==ref,('native decode mismatch',w,h,n)
 peak=0;rms=0
 for i in range(n):
  off=i*extent
  for k in (w*h,w*h//4,w*h//4):
   e=[abs(x-y)for x,y in zip(raw[off:off+k],ref[off:off+k])];peak=max(peak,max(e));rms=max(rms,math.sqrt(sum(i*i for i in e)/k));off+=k
 assert peak<=32 and rms<=6,(w,h,n,peak,rms)
 if static:assert ref==raw and max(k for i,k in enumerate(sizes)if i%8)<min(k for i,k in enumerate(sizes)if i%8==0)
 trace=run([a.ffmpeg,'-v','info','-f','h264','-i','pipe:0','-c','copy','-bsf:v','trace_headers','-f','null','-'],annex,stderr=True).decode(errors='replace')
 cabac=len(re.findall(r'entropy_coding_mode_flag.*?= 1',trace));transform=len(re.findall(r'transform_8x8_mode_flag.*?= 1',trace));assert cabac>0 and transform>0
 cases.append(dict(shape=[w,h],frames=n,i_frames=(n+7)//8,p_frames=n-(n+7)//8,cabac_flags=cabac,transform8x8_enabled_flags=transform,raw_bytes=len(ref),peak=peak,plane_rms=rms,au_sizes=sizes,annexb_sha256=sha(annex),oracle_sha256=sha(ref)))
for label,w,h,n,data in [('unaligned',34,32,2,bytes(34*32*3)),('over-shape',336,16,1,bytes(336*16*3//2)),('zero',16,16,0,b''),('over-count',16,16,33,bytes(384*33)),('short',32,32,2,bytes(32*32*3-1)),('trailing',32,32,1,bytes(32*32*3//2+1))]:
 run([a.candidate,'h264-high-encode55',w,h,n],data,False);rejected.append(label)
print(json.dumps(dict(profile='AVC High I420 CABAC closed GOP8 I/P, 8x8 transform enabled, QP18 25fps packet clock',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected)))
