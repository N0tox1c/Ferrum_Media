"""Raw single-tile JPEG2000 framing differential: FFmpeg-generated synthetic pixels."""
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
def encode(w,h,pix,pred,i,extra=()):
 channels=3 if pix=='rgb24' else 1
 b=bytes((17*x+37*y+11*i+79*c+x*y*i)%256 for y in range(h) for x in range(w) for c in range(channels))
 return run([a.ffmpeg,'-v','error','-f','rawvideo','-pix_fmt',pix,'-s',f'{w}x{h}','-i','-','-frames:v','1','-c:v','jpeg2000','-format','j2k','-pred',str(pred),*extra,'-f','image2pipe','-'],b)
cases=[];reject=[]
for pix in ['rgb24','gray']:
 for pred in [0,1]:
  w,h=47,35
  pics=[encode(w,h,pix,pred,i) for i in range(5)]
  stream=b''.join(pics)
  packets=json.loads(run([a.ffprobe,'-v','error','-f','j2k_pipe','-show_packets','-show_data_hash','sha256','-of','json','-'],stream))['packets']
  assert [(int(p['size']),p['data_hash'].split(':')[1]) for p in packets]==[(len(u),sha(u)) for u in pics]
  expected=b''.join(struct.pack('<I',len(u))+u for u in pics)
  for n in [1,2,7,128,4096,65536]:
   actual=run([a.candidate,'jpeg2000-parse33',str(n)],stream);assert actual==expected
   cases.append([pix,pred,n,len(pics),len(stream),sha(actual)])
  if pix=='rgb24' and pred==1:
   d=pics[0];i=d.index(b'\xff\x90');s=i+6
   negatives={'empty':b'','truncated':d[:-1],'tail':d+b'\xff','concatenated-junk':d+b'ab'+d,
    'zero-psot':d[:s]+bytes(4)+d[s+4:],'huge-psot':d[:s]+bytes([255])*4+d[s+4:],
    'shifted-eoc':d[:s]+(int.from_bytes(d[s:s+4],'big')-1).to_bytes(4,'big')+d[s+4:],
    'wrong-sod':d[:i+12]+b'\xff\x92'+d[i+14:],'shape-change':d+encode(w+1,h,pix,pred,1),
    'multi-tile':encode(w,h,pix,pred,1,('-tile_width','32')),'JP2':b'\0\0\0\x0cjP  '+d}
   for key,bad in negatives.items():
    r=subprocess.run([a.candidate,'jpeg2000-parse33','7'],input=bad,capture_output=True)
    assert r.returncode and not r.stdout,key
    reject.append(key)
print(json.dumps(dict(profile='raw Part 1 fixed SIZ; gray/RGB 8-bit, single tile/part; framing only',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
