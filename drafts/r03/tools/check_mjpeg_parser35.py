"""Baseline MJPEG raw JPEG parse vs FFmpeg 9.1 independently encoded frames."""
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
cases=[];reject=[];saved=[]
for w,h in [(32,32),(47,35)]:
 for fmt in ['yuvj420p','yuvj422p','yuvj444p']:
  stream=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc=s={w}x{h}:rate=5','-frames:v','5','-pix_fmt',fmt,'-c:v','mjpeg','-f','image2pipe','-'])
  packets=json.loads(run([a.ffprobe,'-v','error','-f','mjpeg','-show_packets','-show_data_hash','sha256','-of','json','-'],stream))['packets']
  assert len(packets)==5
  pos=0;expected=b''
  for p in packets:
   n=int(p['size']);v=stream[pos:pos+n];assert sha(v)==p['data_hash'].split(':')[1];expected+=struct.pack('<I',n)+v;pos+=n
  assert pos==len(stream)
  for n in [1,2,7,128,4096,65536]:
   actual=run([a.candidate,'mjpeg-parse35',str(n)],stream);assert actual==expected
   cases.append([w,h,fmt,n,len(packets),len(stream),sha(actual)])
  saved.append(stream[:int(packets[0]['size'])])
d=saved[0];scan=d.index(b'\xff\xda');scan_end=scan+2+int.from_bytes(d[scan+2:scan+4],'big');j=d.index(b'\xff\xc4');e=j+2+int.from_bytes(d[j+2:j+4],'big')
for k,bad in {'empty':b'','truncated':d[:-1],'tail':d+b'\xff','junk':d+b'ab'+d,'no-dht':d[:j]+d[e:],'empty-scan':d[:scan_end]+b'\xff\xd9','progressive':d.replace(b'\xff\xc0',b'\xff\xc2',1),'shape-change':d+saved[-1],'bad-seg-length':d[:j+2]+b'\0\1'+d[j+4:]}.items():
 r=subprocess.run([a.candidate,'mjpeg-parse35','7'],input=bad,capture_output=True);assert r.returncode and not r.stdout,k
 reject.append(k)
print(json.dumps(dict(profile='fixed-shape baseline JPEG single scan, self-contained marker tables, no AVI1/restarts',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
