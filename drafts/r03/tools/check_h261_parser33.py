"""H.261 aligned picture/GOB differential with FFmpeg 9.1 synthetic video."""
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
for w,h in [(176,144),(352,288)]:
 for gop in [1,6]:
  raw=b''.join(bytes(((x//4+y//3+f*7)&255) for y in range(h) for x in range(w))+bytes([118+f,138-f])*(w*h//4) for f in range(6))
  stream=run([a.ffmpeg,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-i','-','-frames:v','6','-c:v','h261','-q:v','5','-g',str(gop),'-f','h261','-'],raw)
  packets=json.loads(run([a.ffprobe,'-v','error','-f','h261','-show_packets','-show_data_hash','sha256','-of','json','-'],stream))['packets']
  assert len(packets)==6
  pics=[];pos=0
  for p in packets:
   n=int(p['size']);v=stream[pos:pos+n];assert sha(v)==p['data_hash'].split(':')[1];pics.append(v);pos+=n
  assert pos==len(stream)
  expected=b''.join(struct.pack('<I',len(u))+u for u in pics)
  for n in [1,2,31,4096,65536]:
   actual=run([a.candidate,'h261-parse33',str(n)],stream);assert actual==expected
   cases.append([w,h,gop,n,len(pics),len(stream),sha(actual)])
  saved.append(pics[0])
d=saved[0]
for k,b in {'empty':b'','prefix':b'\0'+d,'partial-psc':d[:2],'no-gobs':d[:4],'PEI':d[:3]+bytes([d[3]|1])+d[4:],'bad-gob':d[:6]+bytes([d[6]^0x10])+d[7:],'zero-quant':d[:6]+bytes([d[6]&0xf0,d[7]&0x7f])+d[8:],'missing-gobs':d[:len(d)//2],'shape-change':d+saved[-1]}.items():
 r=subprocess.run([a.candidate,'h261-parse33','13'],input=b,capture_output=True)
 assert r.returncode and not r.stdout,k
 reject.append(k)
print(json.dumps(dict(profile='QCIF/CIF octet-aligned pictures full ordered GOBs, no macroblock validation/timing/key classification',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
