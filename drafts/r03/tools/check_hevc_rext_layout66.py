#!/usr/bin/env python3
"""Native HEVC RExt monochrome 10/12 and 4:4:4 8-bit E/D; independent x265 and FFmpeg9.1."""
import argparse,hashlib,json,math,random,struct,subprocess
from pathlib import Path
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
cases=[];rejected=[]
for name,fmt,depth,planes in [('gray10','gray10le',10,1),('gray12','gray12le',12,1),('4448','yuv444p',8,3)]:
 for w,h,kind,preset,qp in [(16,16,'flat','ultrafast',20),(32,16,'ramp','ultrafast',18),(64,48,'noise','veryfast',28),(128,96,'ramp','medium',26),(128,128,'noise','ultrafast',32)]:
  rng=random.Random(w*257+h+depth);raw=[]
  for pi in range(planes):
   scale=1<<(depth-8);lo=16*scale;range_=219*scale
   raw.extend((1<<(depth-1))+pi*3 if kind=='flat' else lo+(13*i+(i//w)*27+pi*177)%range_ if kind=='ramp' else rng.randrange(lo,lo+range_)for i in range(w*h))
  src=bytes(raw) if depth==8 else struct.pack('<%dH'%len(raw),*raw)
  def encode(frames=1,extra='',range_='tv'):
   return run([a.producer,'-v','error','-f','rawvideo','-pix_fmt',fmt,'-s',f'{w}x{h}','-r','25','-i','pipe:0','-frames:v',frames,'-c:v','libx265','-preset',preset,'-x265-params','pools=none:frame-threads=1:wpp=0:slices=1:keyint=1:bframes=0:repeat-headers=1:info=0:aud=0:log-level=error'+extra+(':range=limited' if range_=='tv' else ':range=full'),'-qp',qp,'-color_range',range_,'-f','hevc','pipe:1'],src*frames)
  for source,au in [('x265',encode(extra=':info=1' if preset=='medium' else '')),('native',run([a.candidate,'hevc-rext-intra64',name,w,h],src))]:
   meta=json.loads(run([a.ffprobe,'-v','error','-show_frames','-show_streams','-of','json','-f','hevc','-i','pipe:0'],au));s,=meta['streams'];f,=meta['frames']
   assert (s['width'],s['height'],s['pix_fmt'],f['pict_type'],f['key_frame'])==(w,h,fmt,'I',1) and s['profile']=='Rext',(s['profile'],s['pix_fmt'])
   ref=run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','hevc','-i','pipe:0','-pix_fmt',fmt,'-f','rawvideo','-threads','1','pipe:1'],au)
   got=run([a.candidate,'hevc-rext-decode65',name,w,h],au);assert len(ref)==len(src) and got==ref,('independent exact cross-decoding',name,w,h,source,len(got),len(ref))
   metrics=[]
   if source=='native':
    dst=ref if depth==8 else struct.unpack('<%dH'%len(raw),ref)
    for pi in range(planes):
     l=pi*w*h;r=l+w*h;e=[abs(x-y)for x,y in zip(raw[l:r],dst[l:r])];peak=max(e);rms=math.sqrt(sum(i*i for i in e)/len(e))
     assert peak<=6*scale and rms<=1.5*scale,(name,w,h,kind,peak,rms)
     metrics.append([peak,rms])
   cases.append(dict(profile=name,source=source,shape=[w,h],pattern=kind,preset=preset,qp=qp if source=='x265' else 12,plane_peak_rms=metrics,native_reconstruction_exact=True,raw_bytes=len(ref),packet_sha256=sha(au),oracle_sha256=sha(ref)))
   if kind=='flat' and source=='x265':
    for label,x,ww,hh in [('truncated',au[:len(au)//2],w,h),('duplicate-au',au+au,w,h),('wrong-geometry',au,w+16,h),('full-range',encode(range_='pc'),w,h),('empty',b'',w,h)]:
     run([a.candidate,'hevc-rext-decode65',name,ww,hh],x,False);rejected.append(name+'-D-'+label)
    run([a.candidate,'hevc-rext-decode65','42012',w,h],au,False);rejected.append(name+'-D-wrong-chroma-depth')
   if kind=='flat' and source=='native':
    for label,x,ww,hh in [('short',src[:-1],w,h),('trailing',src+b'x',w,h),('wrong-geometry',src,w+1,h)]:
     run([a.candidate,'hevc-rext-intra64',name,ww,hh],x,False);rejected.append(name+'-E-'+label)
    if depth>8:run([a.candidate,'hevc-rext-intra64',name,w,h],b'\xff'*len(src),False);rejected.append(name+'-E-sample-overflow')
print(json.dumps(dict(profile='HEVC RExt 4448/gray10/gray12 independent transform intra E/D',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,producer=a.producer_sha,cases=cases,rejected=rejected)))
