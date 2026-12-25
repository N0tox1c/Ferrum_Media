#!/usr/bin/env python3
"""Native HEVC Main dyadic mini-GOP8 decode, exact FFmpeg9.1 independent reconstruction."""
import argparse,hashlib,json,struct,subprocess,re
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
def pack(rs):return b''.join(struct.pack('>qqBI',t,d,k,len(au))+au for t,d,k,au in rs)
cases=[];rejected=0
for w,h,n in [(16,16,33),(32,32,17),(64,48,25),(128,96,9)]:
 raw=b''.join(bytes(16+(x*2+y*3+i*2)%220 for y in range(h) for x in range(w))+bytes(32+(x*3+y*2+i)%188 for y in range(h//2) for x in range(w//2))+bytes(48+(x*2-y*3-i)%173 for y in range(h//2) for x in range(w//2))for i in range(n))
 packed=run([a.candidate,'hevc-pyramid-encode51',w,h,n],raw);p=0;records=[];offset={};pos=0
 for i in range(n):
  t,d,key,k=struct.unpack_from('>qqBI',packed,p);assert (t,d,key)==(rank(i)-7,i-10,int(i==0)) and t>=d and 0<k<=524288
  au=packed[p+21:p+21+k];assert len(au)==k;records.append((t,d,key,au));offset[pos]=rank(i);pos+=k;p+=21+k
 assert p==len(packed);annex=b''.join(r[3] for r in records)
 meta=json.loads(run([a.ffprobe,'-v','error','-show_frames','-show_streams','-of','json','-f','hevc','-i','pipe:0'],annex));s,=meta['streams'];frames=meta['frames'];assert len(frames)==n and (s['profile'],s['width'],s['height'],s['pix_fmt'])==('Main',w,h,'yuv420p')
 assert [(offset[int(f['pkt_pos'])],f['pict_type'],f['key_frame']) for f in frames]==[(i,'I' if i==0 else 'P' if i%8==0 else 'B',int(i==0)) for i in range(n)]
 assert int(s['has_b_frames'])==3
 ref=run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','hevc','-i','pipe:0','-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:1'],annex);assert len(ref)==len(raw)
 trace=run([a.ffmpeg,'-v','info','-f','hevc','-i','pipe:0','-c','copy','-bsf:v','trace_headers','-f','null','-'],annex,stderr=True).decode(errors='replace')
 future=len(re.findall(r'used_by_curr_pic_s1_flag\[\d+\].*?= 1',trace));assert future>=7*((n-1)//8)
 cmd=[a.candidate,'hevc-pyramid8-dyadic-decode',w,h,n]
 got=run(cmd,packed);extent=w*h*3//2;assert len(got)==n*(8+extent)
 output=[(struct.unpack_from('>q',got,j)[0],got[j+8:j+8+extent])for j in range(0,len(got),8+extent)]
 assert [t for t,_ in output]==list(range(-7,n-7)) and b''.join(x for _,x in output)==ref,('independent decoded samples mismatch',w,h,n)
 cases.append(dict(shape=[w,h],frames=n,b_frames=7*((n-1)//8),future_reference_flags=future,reorder_depth=3,raw_bytes=len(ref),annexb_sha256=sha(annex),oracle_sha256=sha(ref)))
 t,d,k,au=records[2]
 bad=[records[:2]+[(t+1,d,k,au)]+records[3:],records[:2]+[(t,d+1,k,au)]+records[3:],records[:2]+[(t,d,1,au)]+records[3:],records[:2]+[(t,d,k,au[:5])]+records[3:],records[1:]+records[:1],records[:2]+[records[3],records[2]]+records[4:]]
 for b in bad:run(cmd,pack(b),False);rejected+=1
 for b in (packed[:-1],packed+b'\x00'):run(cmd,b,False);rejected+=1
 run([a.candidate,'hevc-pyramid8-dyadic-decode',w,h,n-1],packed,False);rejected+=1
 run([a.candidate,'hevc-pyramid8-single-mid-decode',w,h,n],packed,False);rejected+=1
print(json.dumps(dict(profile='HEVC Main I420 closed dyadic mini-GOP8 decode, 25fps',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected)))
