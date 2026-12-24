"""Cross-decode VVC intra packets; compare per plane, not compressed bytes."""
import argparse,hashlib,json,random,subprocess,struct
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):
 assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,data):return subprocess.check_output(cmd,input=data,stderr=subprocess.PIPE,timeout=60)
cases=[];rejected=[]
for w,h,k in [(64,64,'flat'),(64,64,'ramp'),(64,64,'noise')]:
 rng=random.Random(42)
 n=w*h
 samples=[513 if k=='flat' else 64+(i*13+i//w*7)%876 if k=='ramp' else rng.randrange(64,941) for i in range(n*3//2)]
 raw=struct.pack('<%dH'%len(samples),*samples)
 blob=run([a.candidate,'video-encode','vvc','yuv420p10le',str(w),str(h)],raw)
 f=json.loads(run([a.ffprobe,'-v','error','-f','vvc','-show_frames','-show_streams','-of','json','pipe:0'],blob))
 frame,=f['frames'];stream,=f['streams'];assert (frame['width'],frame['height'],frame['pix_fmt'],frame['pict_type'],frame['key_frame'])==(w,h,'yuv420p10le','I',1)
 assert stream['codec_name']=='vvc' # profile signalling is unspecified
 dec=run([a.ffmpeg,'-v','error','-xerror','-f','vvc','-i','pipe:0','-f','rawvideo','-pix_fmt','yuv420p10le','pipe:1'],blob)
 assert len(dec)==len(raw)
 errors=[]
 for l,r in [(0,n),(n,5*n//4),(5*n//4,len(samples))]:
  e=[abs(x-y) for x,y in zip(samples[l:r],struct.unpack('<%dH'%len(samples),dec)[l:r])];peak=max(e);rms=(sum(i*i for i in e)/len(e))**.5
  assert peak<=24 and rms<=6,(w,h,k,peak,rms)
  errors.append([peak,rms])
 cases.append(dict(w=w,h=h,pattern=k,profile=stream['profile'],plane_peak_rms=errors,packet_sha=sha(blob),decoded_sha=sha(dec)))
for w,h,fmt,data in [(63,64,'yuv420p10le',bytes(12096)),(128,64,'yuv420p10le',bytes(24576)),(64,64,'yuv420p10le',bytes(12287)),(64,64,'yuv420p10le',b'\xff\xff'*6144),(64,64,'yuv420p',bytes(6144))]:
 q=subprocess.run([a.candidate,'video-encode','vvc',fmt,str(w),str(h)],input=data,capture_output=True,timeout=60)
 assert q.returncode and not q.stdout;rejected.append([w,h,fmt,len(data)])
print(json.dumps(dict(passed=len(cases),cases=cases,rejected=rejected,candidate_sha=a.candidate_sha,reference_sha=a.ffmpeg_sha,probe_sha=a.ffprobe_sha),indent=2))
