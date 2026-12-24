"""Cross-decode HEVC intra packets; compare per plane, not compressed bytes."""
import argparse,hashlib,json,random,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):
 assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,data):return subprocess.check_output(cmd,input=data,stderr=subprocess.PIPE,timeout=60)
cases=[];rejected=[]
for w,h,k in [(16,16,'flat'),(32,16,'ramp'),(64,48,'noise'),(128,96,'ramp'),(256,256,'noise')]:
 rng=random.Random(w*257+h)
 n=w*h
 raw=bytes((128 if k=='flat' else 16+(i*3+i//w*7)%219 if k=='ramp' else rng.randrange(16,235)) for i in range(n*3//2))
 blob=run([a.candidate,'video-encode','hevc','yuv420p',str(w),str(h)],raw)
 f=json.loads(run([a.ffprobe,'-v','error','-f','hevc','-show_frames','-show_streams','-of','json','pipe:0'],blob))
 frame,=f['frames'];stream,=f['streams'];assert (frame['width'],frame['height'],frame['pix_fmt'],frame['pict_type'],frame['key_frame'])==(w,h,'yuv420p','I',1)
 assert stream['codec_name']=='hevc'
 dec=run([a.ffmpeg,'-v','error','-xerror','-f','hevc','-i','pipe:0','-f','rawvideo','-pix_fmt','yuv420p','pipe:1'],blob)
 assert len(dec)==len(raw)
 errors=[]
 for l,r in [(0,n),(n,5*n//4),(5*n//4,len(raw))]:
  e=[abs(x-y) for x,y in zip(raw[l:r],dec[l:r])];peak=max(e);rms=(sum(i*i for i in e)/len(e))**.5
  assert peak<=20 and rms<=5,(w,h,k,peak,rms)
  errors.append([peak,rms])
 cases.append(dict(w=w,h=h,pattern=k,profile=stream['profile'],plane_peak_rms=errors,packet_sha=sha(blob),decoded_sha=sha(dec)))
for w,h,fmt,data in [(17,16,'yuv420p',bytes(408)),(272,16,'yuv420p',bytes(6528)),(16,16,'yuv420p',bytes(383)),(16,16,'rgb24',bytes(768))]:
 q=subprocess.run([a.candidate,'video-encode','hevc',fmt,str(w),str(h)],input=data,capture_output=True,timeout=60)
 assert q.returncode and not q.stdout;rejected.append([w,h,fmt,len(data)])
print(json.dumps(dict(passed=len(cases),cases=cases,rejected=rejected,candidate_sha=a.candidate_sha,reference_sha=a.ffmpeg_sha,probe_sha=a.ffprobe_sha),indent=2))
