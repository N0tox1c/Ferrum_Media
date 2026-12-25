#!/usr/bin/env python3
"""Independent x265 HEVC RExt transform IDR decoding; strict exact FFmpeg9.1 oracle."""
import argparse,hashlib,json,random,struct,subprocess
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
for name,fmt,depth,subx,suby in [('42012','yuv420p12le',12,2,2),('42210','yuv422p10le',10,2,1),('44412','yuv444p12le',12,1,1)]:
 for w,h,kind,preset,qp in [(16,16,'flat','ultrafast',20),(32,16,'ramp','ultrafast',18),(64,48,'noise','veryfast',28),(128,96,'ramp','medium',26),(128,128,'noise','ultrafast',32)]:
  rng=random.Random(w*257+h+depth);raw=[]
  for pi,(pw,ph) in enumerate([(w,h),(w//subx,h//suby),(w//subx,h//suby)]):
   scale=1<<(depth-8);lo=16*scale;range_=219*scale
   raw.extend((1<<(depth-1))+pi*3 if kind=='flat' else lo+(13*i+(i//pw)*27+pi*177)%range_ if kind=='ramp' else rng.randrange(lo,lo+range_)for i in range(pw*ph))
  src=struct.pack('<%dH'%len(raw),*raw)
  def encode(frames=1,extra='',range_='tv'):
   return run([a.producer,'-v','error','-f','rawvideo','-pix_fmt',fmt,'-s',f'{w}x{h}','-r','25','-i','pipe:0','-frames:v',frames,'-c:v','libx265','-preset',preset,'-x265-params','pools=none:frame-threads=1:wpp=0:slices=1:keyint=1:bframes=0:repeat-headers=1:info=0:aud=0:log-level=error'+extra,'-qp',qp,'-color_range',range_,'-f','hevc','pipe:1'],src*frames)
  au=encode(extra=":info=1" if preset=="medium" else "")
  meta=json.loads(run([a.ffprobe,'-v','error','-show_frames','-show_streams','-of','json','-f','hevc','-i','pipe:0'],au));s,=meta['streams'];f,=meta['frames']
  assert (s['width'],s['height'],s['pix_fmt'],f['pict_type'],f['key_frame'])==(w,h,fmt,'I',1) and s['profile']=='Rext',(s['profile'],s['pix_fmt'])
  ref=run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','hevc','-i','pipe:0','-pix_fmt',fmt,'-f','rawvideo','-threads','1','pipe:1'],au)
  got=run([a.candidate,'hevc-rext-decode65',name,w,h],au)
  assert len(ref)==len(src) and got==ref,('independent exact cross-decoding',name,w,h,len(got),len(ref),max((abs(x-y)for x,y in zip(struct.unpack('<%dH'%(len(got)//2),got),struct.unpack('<%dH'%(len(ref)//2),ref))),default=0))
  cases.append(dict(profile=name,shape=[w,h],pattern=kind,preset=preset,qp=qp,native_reconstruction_exact=True,raw_bytes=len(ref),packet_sha256=sha(au),oracle_sha256=sha(ref)))
  if kind=='flat':
   for label,x,ww,hh in [('truncated',au[:len(au)//2],w,h),('duplicate-au',au+au,w,h),('wrong-geometry',au,w+16,h),('full-range',encode(range_='pc'),w,h),('empty',b'',w,h)]:
    run([a.candidate,'hevc-rext-decode65',name,ww,hh],x,False);rejected.append(name+'-'+label)
   alt='44412' if name!='44412' else '42012';run([a.candidate,'hevc-rext-decode65',alt,w,h],au,False);rejected.append(name+'-wrong-chroma-depth')
print(json.dumps(dict(profile='Independent HEVC RExt transform-intra IDR foreign decoder',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,producer=a.producer_sha,cases=cases,rejected=rejected)))
