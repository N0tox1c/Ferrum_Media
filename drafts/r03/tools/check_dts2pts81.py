"""Frame-tick CFR AVC DTS-to-PTS vs pinned FFmpeg9.1 dts2pts.
System libx264 is solely a synthetic source generator; FFmpeg9.1
independent timestamps and retained packet payloads form the oracle."""
import argparse,hashlib,json,struct,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(list(map(str,cmd)),input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
gen=Path('/usr/bin/ffmpeg');gen_sha=sha(gen.read_bytes());gen_version=run([gen,'-version']).decode().splitlines()[0]
cases=[];reject=[];saved={}
def framecrc(cmd):
 lines=run(cmd+['-f','framecrc','pipe:1']).decode().splitlines()
 return [([int(x)for x in l.split(',')[1:5]],'F=0x0' not in l)for l in lines if not l.startswith('#')]
with tempfile.TemporaryDirectory() as td:
 path=Path(td)/'sample.mp4'
 def generate(w,h,fps,n,bframes,profile,keyint=128):
  run([gen,'-v','error','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate={fps}','-frames:v',n,'-c:v','libx264','-profile:v',profile,'-pix_fmt','yuv420p','-x264-params',f'bframes={bframes}:b-adapt=0:b-pyramid=none:ref=2:keyint={keyint}:scenecut=0:repeat-headers=1:aud=1:threads=1','-y',path])
 def compare(w,h,fps,n,bframes,profile):
  generate(w,h,fps,n,bframes,profile)
  cmd=[a.ffmpeg,'-v','error','-i',path,'-map','0:v','-c','copy'];chain='h264_mp4toannexb,setts=time_base=1/'+str(fps)
  before=framecrc(cmd+['-bsf:v',chain+':pts=PTS:dts=DTS'])
  after=framecrc(cmd+['-bsf:v',chain+':pts=NAN,dts2pts'])
  assert before==after,(w,h,fps,n,bframes,profile,before,after)
  raw=run(cmd+['-bsf:v','h264_mp4toannexb','-f','data','pipe:1']);pos=0;inp=b'';exp=b''
  for (r,key) in after:
   dts,pts,duration,k=r;v=raw[pos:pos+k];pos+=k;assert duration==1
   h0=struct.pack('<qIB',dts,k,key);inp+=h0+v;exp+=struct.pack('<q',pts)+h0+v
  assert pos==len(raw) and len(after)==n
  delay=int(bframes!=0);got=run([a.candidate,'dts2pts81',str(delay),'1',str(fps)],inp);assert got==exp
  if bframes:assert any(r[1]>r[0] for r,_ in after) and any(r[1]==r[0]for r,_ in after)
  cases.append([w,h,fps,n,bframes,profile,sha(got)])
  saved[bframes]=(inp,fps)
 for w,h,fps in ((32,32,24),(64,48,25),(96,64,30)):
  for profile in ('baseline','main','high'):
   compare(w,h,fps,9,0,profile)
  for bframes,n in ((1,9),(2,10),(2,13)):
   for profile in ('main','high'):
    compare(w,h,fps,n,bframes,profile)
 # Explicit second IDR outside the single closed GOP profile.
 generate(32,32,25,8,2,'main',4);cmd=[a.ffmpeg,'-v','error','-i',path,'-map','0:v','-c','copy']
 rows=framecrc(cmd+['-bsf:v','h264_mp4toannexb,setts=time_base=1/25:pts=PTS:dts=DTS'])
 raw=run(cmd+['-bsf:v','h264_mp4toannexb','-f','data','pipe:1']);pos=0;multi=b''
 for r,key in rows:
  dts,pts,duration,k=r;multi+=struct.pack('<qIB',dts,k,key)+raw[pos:pos+k];pos+=k
inp,fps=saved[2];n=struct.unpack_from('<I',inp,8)[0];first=inp[:13+n];rest=inp[13+n:];cut=0;at=0
while at<len(inp):
 cut=at;at+=13+struct.unpack_from('<I',inp,at+8)[0]
assert at==len(inp)
for label,delay,clock,v in [('empty',1,fps,b''),('truncated',1,fps,inp[:-1]),('tail',1,fps,inp+b'x'),('delay',2,fps,inp),('B-in-low-delay',0,fps,inp),('no-initial-IDR',1,fps,rest),('wrong-first-key',1,fps,first[:12]+b'\0'+first[13:]+rest),('missing-B-tail',1,fps,inp[:cut]),('dts-gap',1,fps,first+struct.pack('<q',999)+rest[8:]),('bad-key',1,fps,first[:12]+b'\2'+first[13:]),('second-IDR',1,25,multi),('zero-clock',1,0,inp)]:
 r=subprocess.run([a.candidate,'dts2pts81',str(delay),'1',str(clock)],input=v,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append(label)
print(json.dumps(dict(profile='H264 single closed initial IDR, explicit frame tick clock (duration1), POC0 I/P/non-reference B ≤2 or low-delay POC2 I/P; DTS-only contiguous PTS reconstruction; bounded modular POC; no repeated IDR/B pyramid/HEVC',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,generator_sha=gen_sha,generator_version=gen_version,cases=cases,reject=reject)))
