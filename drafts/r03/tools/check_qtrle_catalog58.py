"""Cross-decode actual FFmpeg 9.1 MOV packets, including temporal changes and repeats."""
import argparse,hashlib,json,random,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for v in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+v,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
def run(cmd,b=None,ok=True):
 r=subprocess.run(cmd,input=b,capture_output=True,timeout=60)
 assert ((r.returncode==0) if ok else (r.returncode!=0 and not r.stdout)),(cmd,r.returncode,r.stderr[:350])
 return r.stdout
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
for v,t in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((t+' version 9.1 ').encode())
cases=[];reject=0
with tempfile.TemporaryDirectory() as td:
 path=Path(td)/'frames.mov'
 for pix,wire,c in [('rgb24','rgb24',3),('rgba','argb',4)]:
  for w,h in [(8,4),(130,19),(600,33),(320,240)]:
   rng=random.Random(5700+w); source=bytearray(rng.randbytes(w*h*c));frames=[]
   for i in range(12):
    if i in (1,4,8): # Sparse separated updates in one row, overlapping edge and tail.
     y=i%h
     for x in (0,1,w//2,w-1):
      j=(y*w+x)*c;source[j:j+c]=bytes((i*c+k for k in range(c)))
    elif i in (3,7):
     for y in range(1,h-1):
      j=(y*w+w//3)*c;source[j:j+c*2]=bytes([i]*c*2)
    elif i==10:source[:]=rng.randbytes(len(source))
    frames.append(bytes(source))
   raw=b''.join(frames);cmd=[a.candidate,'qtrle-temporal-decode57',pix,str(w),str(h)]
   run([a.ffmpeg,'-y','-v','error','-f','rawvideo','-s',f'{w}x{h}','-pix_fmt',pix,'-i','pipe:','-c:v','qtrle','-g','100','-pix_fmt',wire,str(path)],raw)
   j=json.loads(run([a.ffprobe,'-v','error','-show_streams','-show_packets','-of','json',str(path)]));st,=j['streams'];assert(st['codec_name'],st['pix_fmt'])==('qtrle',wire)
   mov=path.read_bytes();packs=[mov[int(q['pos']):int(q['pos'])+int(q['size'])] for q in j['packets']]
   flags=[q[4:6] for q in packs];assert len(packs)==12 and b'\x00\x08' in flags and any(len(q)==7 for q in packs)
   coded=b''.join(packs)
   assert run([a.ffmpeg,'-v','error','-xerror','-i',str(path),'-pix_fmt',pix,'-f','rawvideo','pipe:'])==raw
   assert run(cmd,coded)==raw,(pix,w,h)
   upd=next(q for q in packs if q[4:6]==b'\0\x08')
   for invalid in [b'',upd,coded[:-1],coded+b'\0',packs[0]+upd[:8]+b'\0\x01'+upd[10:],packs[0]+upd[:6]+b'\xff\xff'+upd[8:],packs[0]+b'\0\0\0\x07\0\x04\0']:
    run(cmd,invalid,False);reject+=1
   cases.append(dict(pixel=pix,width=w,height=h,frames=len(packs),repeat=sum(len(q)==7 for q in packs),raw_sha=sha(raw),packets_sha=sha(coded)))
print(json.dumps(dict(profile='qtrle catalog rgb-argb-temporal RGB24/ARGB32 D; backpressure, finish, reset and timing checks',cases=cases,positive=len(cases),reject_count=reject,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
