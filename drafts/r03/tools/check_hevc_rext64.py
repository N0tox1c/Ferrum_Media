#!/usr/bin/env python3
"""Native HEVC RExt transform intra 42012/44412 cross-decode."""
import argparse,hashlib,json,math,random,struct,subprocess
from pathlib import Path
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
cases=[];rejected=[]
for name,fmt,depth,subx,suby in [('42012','yuv420p12le',12,2,2),('44412','yuv444p12le',12,1,1)]:
 for w,h,kind in [(16,16,'flat'),(32,16,'ramp'),(64,48,'noise'),(128,96,'ramp'),(128,128,'noise')]:
  rng=random.Random(w*257+h+depth);raw=[];extents=[]
  for pi,(pw,ph) in enumerate([(w,h),(w//subx,h//suby),(w//subx,h//suby)]):
   scale=1<<(depth-8);lo=16*scale;range_=219*scale
   raw.extend((1<<(depth-1))+pi*3 if kind=='flat' else lo+(13*i+(i//pw)*27+pi*177)%range_ if kind=='ramp' else rng.randrange(lo,lo+range_)for i in range(pw*ph))
   extents.append(pw*ph)
  src=struct.pack('<%dH'%len(raw),*raw)
  au=run([a.candidate,'hevc-rext-intra64',name,w,h],src)
  meta=json.loads(run([a.ffprobe,'-v','error','-show_frames','-show_streams','-of','json','-f','hevc','-i','pipe:0'],au));s,=meta['streams'];f,=meta['frames']
  assert (s['width'],s['height'],s['pix_fmt'],f['pict_type'],f['key_frame'])==(w,h,fmt,'I',1) and s['profile']=='Rext',(s['profile'],s['pix_fmt'])
  ref=run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','hevc','-i','pipe:0','-pix_fmt',fmt,'-f','rawvideo','-threads','1','pipe:1'],au)
  got=run([a.candidate,'hevc-rext-reconstruct64',name,w,h],au)
  assert len(ref)==len(src) and got==ref,('independent exact cross-decoding',name,w,h,len(got),len(ref))
  dst=struct.unpack('<%dH'%len(raw),ref);errors=[];pos=0
  for size in extents:
   e=[abs(x-y)for x,y in zip(raw[pos:pos+size],dst[pos:pos+size])];peak=max(e);rms=math.sqrt(sum(i*i for i in e)/size);pos+=size
   assert peak<=24*(1<<(depth-10)) and rms<=6*(1<<(depth-10)),(name,w,h,kind,peak,rms)
   errors.append([peak,rms])
  cases.append(dict(profile=name,shape=[w,h],pattern=kind,plane_peak_rms=errors,native_reconstruction_exact=True,raw_bytes=len(ref),packet_sha256=sha(au),oracle_sha256=sha(ref)))
  if kind=='flat':
   run([a.candidate,'hevc-rext-reconstruct64',name,w,h],au[:len(au)//2],False);rejected.append(name+'-truncated-au')
 n=16*16*2+2*(16//subx)*(16//suby)*2
 for label,w,h,raw in [('unaligned',17,16,bytes(n)),('over-shape',144,16,bytes(n)),('short',16,16,bytes(n-1)),('trailing',16,16,bytes(n+1)),('sample-overflow',16,16,b'\xff'*n)]:
  run([a.candidate,'hevc-rext-intra64',name,w,h],raw,False);rejected.append(name+'-'+label)
run([a.candidate,'hevc-rext-intra64','42210',16,16],bytes(1024),False);rejected.append('42210-unqualified-chroma-quality')
print(json.dumps(dict(profile='HEVC RExt high bit-depth transform-intra independent IDR',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected)))
