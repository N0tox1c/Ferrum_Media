"""Explicit VVC extended-intra profile cross-read with FFmpeg9.1, native fixtures only."""
import argparse,hashlib,json,random,subprocess,struct
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):
 assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,data):return subprocess.check_output(cmd,input=data,stderr=subprocess.PIPE,timeout=120)
cases=[];rejected=[]
for w,h,k in [(64,128,'ramp'),(128,64,'ramp'),(128,128,'flat'),(128,128,'noise'),(64,128,'noise'),(128,64,'noise')]:
 rng=random.Random(42);n=w*h
 samples=[513 if k=='flat' else 64+(i*13+i//w*7)%876 if k=='ramp' else rng.randrange(64,941) for i in range(n*3//2)]
 raw=struct.pack('<%dH'%len(samples),*samples)
 blob=run([a.candidate,'vvc-extended-encode',str(w),str(h)],raw)
 f=json.loads(run([a.ffprobe,'-v','error','-f','vvc','-show_frames','-show_streams','-of','json','pipe:0'],blob))
 frame,=f['frames'];stream,=f['streams']
 assert (frame['width'],frame['height'],frame['pix_fmt'],frame['pict_type'],frame['key_frame'])==(w,h,'yuv420p10le','I',1)
 assert stream['codec_name']=='vvc'
 ref=run([a.ffmpeg,'-v','error','-xerror','-f','vvc','-i','pipe:0','-f','rawvideo','-pix_fmt','yuv420p10le','pipe:1'],blob)
 native=run([a.candidate,'vvc-extended-decode',str(w),str(h)],blob)
 assert len(ref)==len(raw)==len(native) and ref==native
 out=struct.unpack('<%dH'%len(samples),ref);errors=[]
 for l,r in [(0,n),(n,5*n//4),(5*n//4,len(samples))]:
  e=[abs(x-y) for x,y in zip(samples[l:r],out[l:r])];peak=max(e);rms=(sum(i*i for i in e)/len(e))**.5
  assert peak<=24 and rms<=6,(w,h,k,peak,rms)
  errors.append([peak,rms])
 cases.append(dict(w=w,h=h,pattern=k,profile=stream['profile'],bytes=len(native),plane_peak_rms=errors,packet_sha=sha(blob),decoded_sha=sha(native)))
wrong=bytearray(blob);wrong[6]^=1
for name,op,w,h,data in [
 ('bad_sps','decode',128,64,bytes(wrong)),('truncated','decode',128,64,blob[:67]),
 ('merged','decode',128,64,blob+blob),('wrong_geometry','decode',64,128,blob),
 ('legacy_geometry','encode',64,64,bytes(12288)),('odd_geometry','encode',63,128,bytes(24192)),
 ('short','encode',64,128,bytes(24575)),('noncanonical_sample','encode',64,128,b'\xff\xff'*12288)]:
 q=subprocess.run([a.candidate,'vvc-extended-'+op,str(w),str(h)],input=data,capture_output=True,timeout=60)
 assert q.returncode and not q.stdout,name;rejected.append(name)
print(json.dumps(dict(passed=len(cases),cases=cases,rejected=rejected,decoded_bytes=sum(c['bytes'] for c in cases),fixture_origin='native VVC encoder; no independent external VVC encoder available',candidate_sha=a.candidate_sha,reference_sha=a.ffmpeg_sha,probe_sha=a.ffprobe_sha),indent=2))
