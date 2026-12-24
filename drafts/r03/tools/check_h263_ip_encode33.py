#!/usr/bin/env python3
"""Native H.263 baseline I/P GOP8 encoder, independent FFmpeg9.1 decode + local decode."""
import argparse,hashlib,json,math,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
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
for w,h,n,mode in [(128,96,29,'smooth'),(176,144,9,'static'),(352,288,10,'motion')]:
 def plane(pw,ph,c,i):
  xoff=0 if mode=='static' else i*2
  return bytes(32+(x*2+y*3+c*11+xoff)%176 if mode=='smooth' else
               48+(x*2+y*2+c*11)%144 + (28 if (x-i*2 if mode=='motion' else x)%pw<pw//3 and ph//4<y<ph//2 else 0)
               for y in range(ph) for x in range(pw))
 raw=b''.join(plane(w,h,0,i)+plane(w//2,h//2,1,i)+plane(w//2,h//2,2,i) for i in range(n))
 packed=run([a.candidate,'h263-ip-encode33',w,h,n],raw);at=0;packets=[]
 for i in range(n):
  k=struct.unpack_from('>I',packed,at)[0];data=packed[at+4:at+4+k];at+=4+k
  assert 0<k<=524288 and len(data)==k
  assert data[:2]==bytes(2) and (data[2]>>2)==32
  assert ((data[2]&3)<<6 | data[3]>>2)==(i*1200+500)//1001
  packets.append(data)
 assert at==len(packed)
 es=b''.join(packets)
 refs=json.loads(run([a.ffprobe,'-v','error','-f','h263','-i','-','-show_frames','-show_streams','-of','json'],es))
 s,=refs['streams'];f=refs['frames']
 assert s['codec_name']=='h263' and len(f)==n
 assert all((v['width'],v['height'],v['pix_fmt'])==(w,h,'yuv420p') for v in f)
 assert [v['pict_type'] for v in f]==['I' if i%8==0 else 'P' for i in range(n)]
 assert [i for i,v in enumerate(f) if v['key_frame']]==list(range(0,n,8))
 if mode=='static':assert sum(len(x) for i,x in enumerate(packets) if i%8!=0)<sum(len(x) for i,x in enumerate(packets) if i%8==0)*3
 ref=run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','h263','-i','-','-pix_fmt','yuv420p','-fps_mode','passthrough','-f','rawvideo','-'],es)
 restarts=0
 for start in range(8,n,8):
  group=b''.join(packets[start:start+8])
  restarted=run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','h263','-i','-','-pix_fmt','yuv420p','-fps_mode','passthrough','-f','rawvideo','-'],group)
  extent=w*h*3//2
  assert restarted==ref[start*extent:min(n,start+8)*extent]
  restarts+=1
 record=b''.join(struct.pack('<qI',i-5,len(data))+data for i,data in enumerate(packets))
 native=run([a.candidate,'h263-ip-decode',w,h],record)
 assert len(ref)==len(raw)==len(native)
 peak=max(abs(i-j)for i,j in zip(ref,raw));rms=math.sqrt(sum((i-j)**2 for i,j in zip(ref,raw))/len(ref))
 diff=max(abs(i-j)for i,j in zip(ref,native))
 assert peak<=32 and rms<=6 and diff<=2,(w,h,mode,peak,rms,diff)
 cases.append(dict(shape=[w,h],frames=n,i_frames=len(range(0,n,8)),p_frames=n-len(range(0,n,8)),mode=mode,gop_restarts=restarts,plane_bytes=len(ref),coded_bytes=len(es),peak=peak,rms=rms,native_delta=diff,stream_sha256=sha(es),decode_sha256=sha(ref)))
for name,w,h,n,data in [('short',128,96,2,bytes(36863)),('extra',128,96,1,bytes(18433)),('odd',33,32,1,bytes(1584)),('small',16,16,1,bytes(384)),('oversize',272,32,1,bytes(13056)),('excess',128,96,33,bytes(18432*33)),('zero',128,96,0,bytes(1))]:
 run([a.candidate,'h263-ip-encode33',w,h,n],data,False);rejected.append(name)
print(json.dumps(dict(profile='H263 baseline I/P GOP8 QP3',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases,rejected=rejected)))
