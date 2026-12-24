"""JPEG APP insertion, native filter vs FFmpeg 9.1 on generated baseline frames."""
import argparse, hashlib, json, struct, subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):
 p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:
 assert sha(Path(v).read_bytes())==h
def run(argv,b=b''):return subprocess.check_output(argv,input=b)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
def rec(marker,payload):
 v=bytes([255,marker])+struct.pack('>H',2+len(payload))+payload
 return struct.pack('>I',len(v))+v
cases=[];reject=[]
for w,h in [(32,32),(47,35),(128,96)]:
 for fmt in ['yuvj420p','yuvj444p']:
  b=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc=s={w}x{h}','-frames:v','1','-pix_fmt',fmt,'-c:v','mjpeg','-f','image2pipe','-'])
  for side in [rec(0xe1,b'urn:ferrum:test'),rec(0xef,b'\0\xff\xd8\xff\xd9')]:
   actual=run([a.candidate,'jpegapp34',side.hex()],b)
   oracle=run([a.ffmpeg,'-v','error','-f','mjpeg','-i','-','-c','copy','-bsf:v','jpegapp=sidecar='+side.hex(),'-f','image2pipe','-'],b)
   assert actual==oracle
   def decode(x):return run([a.ffmpeg,'-v','error','-f','mjpeg','-i','-','-pix_fmt','rgb24','-f','rawvideo','-'],x)
   assert decode(b)==decode(actual)
   cases.append([w,h,fmt,len(side),sha(actual)])
   good=side
for k,s,bad in [('empty',b'',b),('multi-record',good+good,b),('non-app',rec(0xfe,b'a'),b),('app0',rec(0xe0,b'a'),b),('length',good[:-1],b),('bad-internal-length',good[:6]+b'\0\0'+good[8:],b),('truncated-image',good,b[:-1]),('two-pictures',good,b+b),('not-jpeg',good,b'not-jpeg')]:
 r=subprocess.run([a.candidate,'jpegapp34',s.hex()],input=bad,capture_output=True);assert r.returncode and not r.stdout,k
 reject.append(k)
print(json.dumps(dict(profile='baseline single scan JPEG one APP1..15 validated record insert',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
