"""FFmpeg9.1 exact Commodore CDXL video-only chunky/indexed/HAM profiles."""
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
def packet(w,h,t,info,bpp,pal,body):
 b=bytearray(32);b[0]=t;b[1]=info
 struct.pack_into('>IIIHHBBHH',b,2,32+len(pal)+len(body),0,1,w,h,0,bpp,len(pal),0)
 return bytes(b)+pal+body
def planes(w,h,bpp,codes,line):
 stride=(w+15)//16*2;b=bytearray(stride*h*bpp)
 for y in range(h):
  for x in range(w):
   for j in range(bpp):
    if codes[y*w+x]>>j&1:b[((y*bpp+j) if line else (j*h+y))*stride+x//8]|=128>>(x%8)
 return bytes(b)
def build(w,h,t,fmt,bpp,ham):
 rng=random.Random(w*h+t+bpp+ham);n=w*h
 if bpp==24:
  raw=bytes(rng.randrange(256) for _ in range(n*3));return packet(w,h,t,0x20,24,b'',raw),raw
 entries=1<<(bpp-2 if ham else bpp)
 if t==1:
  vals=[rng.randrange(4096) for _ in range(entries)]
  pal=b''.join(struct.pack('>H',v) for v in vals)
  colors=[tuple(((v>>s)&15)*17 for s in (8,4,0)) for v in vals]
 else:
  colors=[tuple(rng.randrange(256) for _ in range(3)) for i in range(entries)]
  pal=bytes(v for color in colors for v in color)
 # Cycle the complete code space, with each row offset to stress resets.
 codes=[(x+y*17)%(1<<bpp) for y in range(h) for x in range(w)]
 if ham:
  codes=[((x%4)<<(bpp-2))|((x*13+y*7)%entries) for y in range(h) for x in range(w)]
  if w>1:
   for y in range(1,h):codes[y*w]=entries|(y%entries)
 body=planes(w,h,bpp,codes,fmt==0x80);raw=bytearray()
 for y in range(h):
  hold=list(colors[0])
  for code in codes[y*w:(y+1)*w]:
   if not ham:raw.extend(colors[code]);continue
   op,arg=divmod(code,entries)
   if op==0:hold=list(colors[arg])
   else:
    c=(None,2,0,1)[op];hold[c]=arg*17 if bpp==6 else (arg<<2)|(hold[c]&3)
   raw.extend(hold)
 return packet(w,h,t,fmt|int(ham),bpp,pal,body),bytes(raw)
cases=[];reject=0
for w,h in [(3,5),(16,2),(17,7),(272,5),(320,240)]:
 profiles=[(0,0x20,24,False),(1,0x20,24,False)]
 # Exhaust each palette depth for the two arrangements and both color widths
 # at representative geometry, and retain multi-size corner-depth tests.
 depths=range(1,9) if w==17 else (1,4,8)
 profiles +=[(t,f,b,False) for t in (0,1) for f in (0,0x80) for b in depths]
 profiles +=[(1,f,b,True) for f in (0,0x80) for b in (6,8)]
 for t,fmt,bpp,ham in profiles:
  wire,expected=build(w,h,t,fmt,bpp,ham)
  meta=json.loads(run([a.ffprobe,'-v','error','-f','cdxl','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height','-show_data_hash','SHA256','-of','json','pipe:'],wire))
  st=meta['streams'][0]
  assert (st['codec_name'],st['width'],st['height'])==('cdxl',w,h) and meta['packets'][0]['data_hash']=='SHA256:'+sha(wire)
  raw=run([a.ffmpeg,'-v','error','-xerror','-f','cdxl','-i','pipe:','-frames:v','1','-pix_fmt','rgb24','-f','rawvideo','pipe:'],wire)
  assert raw==expected,(w,h,t,fmt,bpp,ham,len(raw),len(expected),[(i,x,y) for i,(x,y) in enumerate(zip(raw,expected)) if x!=y][:8])
  cmd=[a.candidate,'video-decode','cdxl','rgb24',str(w),str(h)]
  assert run(cmd,wire)==raw
  for bad in [wire[:-1],wire+b'0',bytes([2])+wire[1:],wire[:1]+bytes([wire[1]|0x10])+wire[2:],wire[:22]+b'\0\1'+wire[24:],wire[:24]+b'\1'+wire[25:]]:
   run(cmd,bad,True);reject+=1
  if t==1 and bpp!=24:
   run(cmd,wire[:32]+b'\xf0'+wire[33:],True);reject+=1
  for bad in [wire[:14]+struct.pack('>H',w+1)+wire[16:],wire[:19]+b'\0'+wire[20:],wire[:1]+b'\x40'+wire[2:]]:
   run(cmd,bad,True);reject+=1
  run([a.candidate,'video-decode','cdxl','bgr24',str(w),str(h)],wire,True);reject+=1
  cases.append(dict(w=w,h=h,type=t,fmt=fmt,bpp=bpp,ham=ham,wire=sha(wire),raw=sha(raw)))
print(json.dumps(dict(profile='Commodore CDXL video-only independent chunky RGB24, 1..8 indexed planar/line 12/24bit palettes, standard HAM6/HAM8; no audio/extension',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
