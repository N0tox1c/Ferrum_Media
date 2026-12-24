"""Native H261 intra QCIF/CIF independent pixel checks against FFmpeg9.1."""
import argparse,hashlib,json,pathlib,subprocess
a=argparse.ArgumentParser()
for k in ('ffmpeg','ffmpeg-sha','candidate','candidate-sha'):a.add_argument('--'+k,required=True)
a=a.parse_args();ff=a.ffmpeg;fm=a.candidate
def sha(x):return hashlib.sha256(x).hexdigest()
for k in ('ffmpeg','candidate'):assert sha(pathlib.Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.run(cmd,input=b,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True,timeout=60).stdout
cases=[];rejected=[]
for w,h in ((176,144),(352,288)):
 for pat in ('flat','ramp','checker'):
  n=w*h;raw=bytes([96])*n+bytes([128])*(n//2) if pat=='flat' else bytes(16+(i%w)*219//(w-1) for i in range(n))+bytes([128])*(n//2) if pat=='ramp' else bytes(64 if ((i%w)//16+(i//w)//16)%2 else 192 for i in range(n))+bytes([90])*(n//4)+bytes([180])*(n//4)
  def encode_ref():return run([ff,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:0','-frames:v','1','-c:v','h261','-q:v','3','-f','h261','pipe:1'],raw)
  for origin,packet in [('native',run([fm,'video-encode','h261','yuv420p',str(w),str(h)],raw)),('reference',encode_ref())]:
   d=run([fm,'video-decode','h261','yuv420p',str(w),str(h)],packet)
   r=run([ff,'-v','error','-f','h261','-i','pipe:0','-frames:v','1','-f','rawvideo','-pix_fmt','yuv420p','pipe:1'],packet)
   assert len(r)==len(d)==len(raw)
   peak=max(abs(i-j)for i,j in zip(d,r));rms=(sum((i-j)**2 for i,j in zip(d,r))/len(r))**.5
   error=(sum((i-j)**2 for i,j in zip(raw,r))/len(r))**.5
   assert peak<=2 and rms<=0.75 and error<=8,(w,h,pat,origin,peak,rms,error)
   cases.append(dict(w=w,h=h,pattern=pat,origin=origin,peak=peak,rms=rms,source_rms=error,bytes=len(r),sha=sha(r)))
for cmd,b,why in [(['video-encode','h261','yuv420p','64','48'],raw,'geometry'),(['video-decode','h261','yuv420p','176','144'],packet,'wrong_shape'),(['video-decode','h261','yuv420p','352','288'],packet[:-5],'truncated'),(['video-decode','h261','yuv420p','352','288'],packet+packet,'multiple')]:
 r=subprocess.run([fm]+cmd,input=b,capture_output=True,timeout=10);assert r.returncode and not r.stdout;rejected.append(why)
print(json.dumps(dict(passed=len(cases),cases=cases,rejected=rejected)))
