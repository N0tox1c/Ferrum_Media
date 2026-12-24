"""Abbreviated AVI1 MJPEG to self-contained JPEG vs FFmpeg 9.1 BSF."""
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
cases=[];reject=[]
def strip(b):
 out=b'\xff\xd8\xff\xe0\0\x10AVI1'+bytes(10);i=2;dht=None
 while i<len(b):
  n=int.from_bytes(b[i+2:i+4],'big');m=b[i+1]
  if m==0xda:out+=b[i:];break
  if m==0xc4:dht=b[i:i+n+2]
  elif m not in (0xe0,0xfe):out+=b[i:i+n+2]
  i+=n+2
 assert dht and len(dht)==420
 return out,dht
for w,h in [(32,32),(47,35),(128,96)]:
 for fmt in ['yuvj420p','yuvj422p','yuvj444p']:
  b=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc=s={w}x{h}','-frames:v','1','-pix_fmt',fmt,'-c:v','mjpeg','-huffman','default','-f','image2pipe','-'])
  src,dht=strip(b)
  actual=run([a.candidate,'mjpeg2jpeg35'],src)
  oracle=run([a.ffmpeg,'-v','error','-f','mjpeg','-i','-','-c','copy','-bsf:v','mjpeg2jpeg','-f','image2pipe','-'],src)
  assert actual==oracle and actual[20:440]==dht and actual[440:]==src[20:]
  def decode(x):return run([a.ffmpeg,'-v','error','-f','mjpeg','-i','-','-pix_fmt','rgb24','-f','rawvideo','-'],x)
  assert decode(b)==decode(actual)
  cases.append([w,h,fmt,len(src),len(actual),sha(actual)])
for k,raw in {'ordinary-jpeg':b,'empty':b'','truncated':src[:-1],'nonzero-field':src[:10]+b'\1'+src[11:],'already-dht':src[:20]+dht+src[20:],'two-pictures':src+src,'progressive-sof':src.replace(b'\xff\xc0',b'\xff\xc2',1),'unknown-marker':src[:20]+b'\xff\xe1\0\x02'+src[20:]}.items():
 r=subprocess.run([a.candidate,'mjpeg2jpeg35'],input=raw,capture_output=True);assert r.returncode and not r.stdout,k
 reject.append(k)
print(json.dumps(dict(profile='AVI1 zero-filled one-frame baseline, no DHT, fixed Annex K, JFIF output',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
