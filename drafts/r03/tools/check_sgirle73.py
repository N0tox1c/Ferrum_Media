"""FFmpeg9.1 exact SGIRLE rle1 decode to RGB24: runs, literals, cross-row spans."""
import argparse,hashlib,json,random,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for v in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+v,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
def run(cmd,b=b'',reject=False):
 r=subprocess.run(cmd,input=b,capture_output=True,timeout=60)
 assert ((r.returncode!=0 and not r.stdout) if reject else r.returncode==0),(cmd,r.stderr[:450])
 return r.stdout
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
for v,t in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((t+' version 9.1 ').encode())
def packet(n,mode):
 rng=random.Random(n);wire=bytearray();pixels=bytearray()
 while len(pixels)<n:
  left=n-len(pixels)
  if mode=='repeat' or mode=='mixed' and rng.randrange(2)==0:
   count=min(left,191 if mode=='repeat' else rng.randrange(1,192));v=rng.randrange(256)
   wire.extend([count,v]);pixels.extend([v]*count)
  else:
   count=min(left,63 if mode=='literal' else rng.randrange(1,64))
   values=bytes((len(pixels)+i)&255 for i in range(count)) if mode=='literal' else bytes(rng.randrange(256) for _ in range(count))
   wire.append(192+count);wire.extend(values);pixels.extend(values)
 return bytes(wire),bytes(pixels)
cases=[];reject=0
with tempfile.TemporaryDirectory() as d:
 tmp=Path(d)/'sgirle.mov'
 for w,h in [(1,1),(3,5),(8,8),(32,8),(63,4),(191,3),(259,13),(640,360)]:
  run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc=size={w}x{h}','-frames:v','1','-pix_fmt','rgb24','-c:v','rawvideo','-threads','1','-y',str(tmp)])
  base=tmp.read_bytes()
  for mode in ('repeat','literal','mixed'):
   wire,packed=packet(w*h,mode)
   mov=bytearray(base.replace(b'raw ',b'rle1'));at=base.index(b'mdat')+4;j=base.index(b'stsz')+8
   assert int.from_bytes(base[j:j+4],'big')>=len(wire)
   mov[at:at+len(wire)]=wire;mov[j:j+4]=len(wire).to_bytes(4,'big');tmp.write_bytes(mov)
   meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height,pix_fmt','-show_data_hash','SHA256','-of','json',str(tmp)]))
   st=meta['streams'][0]
   assert (st['codec_name'],st['width'],st['height'],st['pix_fmt'])==('sgirle',w,h,'bgr8') and meta['packets'][0]['data_hash']=='SHA256:'+sha(wire)
   raw=run([a.ffmpeg,'-v','error','-xerror','-i',str(tmp),'-frames:v','1','-pix_fmt','rgb24','-f','rawvideo','pipe:1'])
   expected=bytes(c for v in packed for c in ((v>>5)*36,(v&7)*36,((v>>3)&3)*85))
   assert raw==expected
   cmd=[a.candidate,'video-decode','sgirle','rgb24',str(w),str(h)]
   assert run(cmd,wire)==raw
   for bad in [wire[:-1],wire+b'0',bytes([0])+wire[1:],bytes([192])+wire[1:],wire+b'\x01\xff']:
    run(cmd,bad,True);reject+=1
   run([a.candidate,'video-decode','sgirle','gray',str(w),str(h)],wire,True);reject+=1
   cases.append(dict(w=w,h=h,mode=mode,wire=sha(wire),raw=sha(raw)))
print(json.dumps(dict(profile='SGIRLE RBG323 packed runs/literals complete independent raster, tight RGB24 expanded exact FFmpeg converted output; unknown opcodes/trailing bytes rejected',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
