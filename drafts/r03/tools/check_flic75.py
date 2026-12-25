"""FFmpeg9.1 exact FLIC/FLC BGR24 independent frame chunks."""
import argparse,hashlib,json,random,struct,subprocess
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
def frame(kind,b):
 chunk=struct.pack('<IH',len(b)+6,kind)+b
 return struct.pack('<IHH8s',len(chunk)+16,0xf1fa,1,bytes(8))+chunk
def header(w,h,length,typ):
 b=bytearray(128);struct.pack_into('<IHHHHHHI',b,0,128+length,typ,1,w,h,24,3,40);return bytes(b)
def build(w,h,kind,pattern):
 row=w*3;stride=(w+1)//2*2*3;rng=random.Random(w*h*kind)
 if kind==13:return b'',bytes(w*h*3)
 if kind in (16,26):
  rows=[bytes(rng.randrange(256) for _ in range(row)) for _ in range(h)]
  return b''.join(r+bytes([0x99])*(stride-row) for r in rows),b''.join(rows)
 lanes=3 if kind==25 else 1;units=row//lanes
 packet=bytearray();pixels=bytearray()
 for y in range(h):
  written=0;commands=bytearray();nops=0
  while written<units:
   # Positive runs up to 127, negative literal runs through signed -128.
   repeat=pattern=='repeat' or pattern.startswith('mixed') and rng.randrange(2)==0
   n=min(units-written,(127 if repeat else 128) if not pattern.startswith('mixed') else rng.randrange(1,128));nops+=1
   if repeat:
    v=bytes(rng.randrange(256) for _ in range(lanes));commands.append(n);commands.extend(v);pixels.extend(v*n)
   else:
    v=bytes(rng.randrange(256) for _ in range(n*lanes));commands.append(256-n);commands.extend(v);pixels.extend(v)
   written+=n
  packet.append(nops&255);packet.extend(commands)
 if pattern=='mixed-padded' and len(packet)%2:packet.append(0)
 return bytes(packet),bytes(pixels)
cases=[];reject=0
for w,h in [(1,1),(3,5),(8,8),(43,4),(128,3),(129,7),(640,360)]:
 for kind,pattern in [(13,'black'),(16,'copy'),(26,'copy')]+[(k,p) for k in (15,25) for p in ('repeat','literal','mixed','mixed-padded')]:
  data,expected=build(w,h,kind,pattern);packet=frame(kind,data)
  typ=0xaf44 if kind in (25,26) else 0xaf12
  extra=header(w,h,len(packet),typ);env=extra+packet
  meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height,pix_fmt','-show_data_hash','SHA256','-of','json','pipe:'],env))
  st=meta['streams'][0]
  assert (st['codec_name'],st['width'],st['height'],st['pix_fmt'])==('flic',w,h,'bgr24') and meta['packets'][0]['data_hash']=='SHA256:'+sha(packet)
  raw=run([a.ffmpeg,'-v','error','-xerror','-i','pipe:','-frames:v','1','-pix_fmt','bgr24','-f','rawvideo','pipe:'],env)
  assert raw==expected,(w,h,kind,pattern,len(raw),len(expected))
  cmd=[a.candidate,'video-decode','flic','bgr24',str(w),str(h)]
  ext=[a.candidate,'flic-decode75',str(w),str(h),extra.hex()]
  assert run(cmd,packet)==raw and run(ext,packet)==raw
  for bad in [packet[:-1],packet+b'0',packet[:4]+b'\0\0'+packet[6:],packet[:6]+b'\2\0'+packet[8:],frame(7,data),frame(13,b'\0')]:
   run(cmd,bad,True);reject+=1
  invalid_header=bytearray(extra);invalid_header[12]=8
  run([a.candidate,'flic-decode75',str(w),str(h),invalid_header.hex()],packet,True);reject+=1
  if kind in (15,25):
   run(cmd,frame(kind,data[:1]+b'\0'+data[2:]),True);reject+=1
  cases.append(dict(w=w,h=h,kind=kind,pattern=pattern,packet=sha(packet),raw=sha(raw)))
print(json.dumps(dict(profile='FLIC/FLC 24bit BGR complete keyframe BLACK, BYTE_RUN, COPY, DTA_BRUN, DTA_COPY; optional validated 128-byte header; no paletted/delta/metadata',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
