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
for w,h in [(32,32),(47,35),(128,96)]:
 for fmt in ['yuvj420p','yuvj422p','yuvj444p']:
  b=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc=s={w}x{h}','-frames:v','1','-pix_fmt',fmt,'-c:v','mjpeg','-huffman','default','-f','image2pipe','-'])
  actual=run([a.candidate,'mjpegadump37'],b)
  oracle=run([a.ffmpeg,'-v','error','-f','mjpeg','-i','-','-c','copy','-bsf:v','mjpegadump','-f','image2pipe','-'],b)
  assert actual==oracle and actual[46:]==b[2:]
  cases.append([w,h,fmt,len(b),len(actual),sha(actual)])
for k,raw in {'empty':b'','truncated':b[:-1],'already-app1':actual,'two-pictures':b+b,'progressive-sof':b.replace(b'\xff\xc0',b'\xff\xc2',1),'unknown-marker':b[:2]+b'\xff\xc8\0\x02'+b[2:]}.items():
 r=subprocess.run([a.candidate,'mjpegadump37'],input=raw,capture_output=True);assert r.returncode and not r.stdout,k
 reject.append(k)
print(json.dumps(dict(profile='QuickTime MJPEG-A single baseline picture',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
