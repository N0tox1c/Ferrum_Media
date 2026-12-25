#!/usr/bin/env python3
"""HEVC Main hierarchical closed mini-GOP8: real B frames, PTS/DTS/order, FFmpeg9.1 oracle."""
import argparse,hashlib,json,math,struct,subprocess,re
from pathlib import Path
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
def rank(i):return 0 if i==0 else (i-1)//8*8+[8,4,2,1,3,6,5,7][(i-1)%8]
cases=[];rejected=[]
for w,h,n in [(16,16,33),(32,32,17),(64,48,25),(128,96,9)]:
 raw=b''.join(bytes(16+(x*2+y*3+i*2)%220 for y in range(h) for x in range(w))+bytes(32+(x*3+y*2+i)%188 for y in range(h//2) for x in range(w//2))+bytes(48+(x*2-y*3-i)%173 for y in range(h//2) for x in range(w//2))for i in range(n))
 packed=run([a.candidate,'hevc-pyramid-encode51',w,h,n],raw);p=0;packets=[];offset={};pos=0
 for i in range(n):
  t,d,key,k=struct.unpack_from('>qqBI',packed,p);assert (t,d,key)==(rank(i)-7,i-10,int(i==0)) and t>=d and 0<k<=524288
  au=packed[p+21:p+21+k];assert len(au)==k;packets.append(au);offset[pos]=rank(i);pos+=k;p+=21+k
 assert p==len(packed);annex=b''.join(packets)
 meta=json.loads(run([a.ffprobe,'-v','error','-show_frames','-show_streams','-of','json','-f','hevc','-i','pipe:0'],annex));s,=meta['streams'];frames=meta['frames'];assert len(frames)==n and (s['profile'],s['width'],s['height'],s['pix_fmt'])==('Main',w,h,'yuv420p')
 assert [(offset[int(f['pkt_pos'])],f['pict_type'],f['key_frame']) for f in frames]==[(i,'I' if i==0 else 'P' if i%8==0 else 'B',int(i==0)) for i in range(n)]
 assert int(s['has_b_frames'])>=3
 ref=run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','hevc','-i','pipe:0','-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:1'],annex);assert len(ref)==len(raw)
 e=[abs(x-y)for x,y in zip(raw,ref)];peak=max(e);rms=math.sqrt(sum(i*i for i in e)/len(e));assert peak<=20 and rms<=5,(w,h,n,peak,rms)
 trace=run([a.ffmpeg,'-v','info','-f','hevc','-i','pipe:0','-c','copy','-bsf:v','trace_headers','-f','null','-'],annex,stderr=True).decode(errors='replace')
 future=len(re.findall(r'used_by_curr_pic_s1_flag\[\d+\].*?= 1',trace));assert future>=7*((n-1)//8),('actual future-reference flags',future,trace[-500:])
 cases.append(dict(shape=[w,h],frames=n,b_frames=7*((n-1)//8),anchors=(n-1)//8,future_reference_flags=future,reorder_depth=int(s['has_b_frames']),raw_bytes=len(raw),peak=peak,rms=rms,annexb_sha256=sha(annex),oracle_sha256=sha(ref)))
for label,w,h,n,data in [('short',16,16,9,bytes(384)),('unaligned',18,16,9,bytes(18*16*3//2*9)),('extra',16,16,9,bytes(384*9+1)),('over-cap',16,16,41,bytes(384*41)),('zero',16,16,0,b''),('partial-mini-gop',16,16,10,bytes(384*10)),('no-mini-gop',16,16,1,bytes(384)),('oversize',144,16,9,bytes(144*16*3//2*9))]:
 run([a.candidate,'hevc-pyramid-encode51',w,h,n],data,False);rejected.append(label)
print(json.dumps(dict(profile='HEVC Main I420 hierarchical mini-GOP8, base QP12, explicit display/decode timestamps and future references',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases,rejected=rejected)))
