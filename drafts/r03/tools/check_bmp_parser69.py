"""BMP incremental packet boundaries vs pinned FFprobe, generated image inputs."""
import argparse,hashlib,json,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(cmd,input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
def frames(b):
 o=[]
 while b:
  n=struct.unpack_from('<I',b,2)[0];assert n>54 and n<=len(b)
  o.append(b[:n]);b=b[n:]
 return o
def top(b):
 b=bytearray(b);off=struct.unpack_from('<I',b,10)[0];h=struct.unpack_from('<i',b,22)[0];stride=(len(b)-off)//h
 struct.pack_into('<i',b,22,-h);rows=[bytes(b[i:i+stride]) for i in range(off,len(b),stride)]
 b[off:]=b''.join(rows[::-1]);return bytes(b)
def indexed(w,h,d,count):
 stride=((w*d+31)//32)*4;pic=bytearray()
 for y in range(h):
  row=bytearray(stride)
  for x in range(w):
   v=(x+y)%count
   if d==4:row[x//2]|=v<<((1-x%2)*4)
   elif d==1:row[x//8]|=v<<(7-x%8)
   else:row[x]=v
  pic.extend(row)
 pal=bytes(v for i in range(count) for v in (i*37%256,i*71%256,i*91%256,0));off=54+len(pal)
 return b'BM'+struct.pack('<IHHIIiiHHIIiiII',off+len(pic),0,0,off,40,w,h,1,d,0,len(pic),0,0,count,count)+pal+pic
def meta(q):
 w,h,d=struct.unpack_from('<iiH',q,18)[0],struct.unpack_from('<i',q,22)[0],struct.unpack_from('<H',q,28)[0]
 c=struct.unpack_from('<I',q,30)[0];return struct.pack('<IIIHIB',len(q),w,abs(h),d,c,h<0)
cases=[];reject=[];saved=[]
def compare(label,seq):
 wire=b''.join(seq);m=json.loads(run([a.ffprobe,'-v','error','-f','bmp_pipe','-show_packets','-show_entries','packet=size,flags,data_hash','-show_data_hash','SHA256','-of','json','pipe:0'],wire))
 assert [(int(q['size']),q['flags'],q['data_hash']) for q in m['packets']]==[(len(q),'K__','SHA256:'+sha(q)) for q in seq],label
 expected=b''.join(meta(q)+q for q in seq)
 for chunk in (1,7,53,54,1024,65536):
  got=run([a.candidate,'bmp-parse69',str(chunk)],wire);assert got==expected,(label,chunk)
  cases.append([label,chunk,len(seq),sha(got)])
for w,h in ((19,13),(32,30),(97,71)):
 for pix in ('bgr24','bgra','rgb555le','rgb565le','rgb444le','gray','pal8','monob'):
  seq=frames(run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc=size={w}x{h}','-frames:v','2','-pix_fmt',pix,'-c:v','bmp','-threads','1','-f','image2pipe','pipe:1']))
  assert len(seq)==2
  compare([w,h,pix],seq)
  t=top(seq[1]);compare([w,h,pix,'top-down'],[seq[0],t])
  cmd=[a.ffmpeg,'-v','error','-xerror','-f','bmp_pipe','-i','pipe:0','-frames:v','1','-pix_fmt','rgb24','-f','rawvideo','pipe:1']
  reference=run(cmd,seq[1]);assert len(reference)==w*h*3 and run(cmd,t)==reference
  saved.append(seq[0])
 # Four-bit, partial palettes and mixed depth/orientation; decode reference to
 # confirm these synthetic inputs are valid BMPs, not just parseable.
 seq=[indexed(w,h,4,7),indexed(w,h,8,11),indexed(w,h,1,1)]
 for q in seq:
  rgb=run([a.ffmpeg,'-v','error','-xerror','-f','bmp_pipe','-i','pipe:0','-frames:v','1','-pix_fmt','rgb24','-f','rawvideo','pipe:1'],q);assert len(rgb)==w*h*3
 compare([w,h,'partial-palette'],seq)
compare('mixed-geometry',saved[::8])
b=saved[0];bitfield=saved[3];palette=indexed(19,13,4,7)
def mutate(b,o,x):return b[:o]+x+b[o+len(x):]
for label,q in [('empty',b''),('trunc',b[:-1]),('tail',b+b'x'),('magic',mutate(b,0,b'BA')),('reserved',mutate(b,6,b'\1')),('dib',mutate(b,14,b'\x0c')),('width-zero',mutate(b,18,bytes(4))),('height-min',mutate(b,22,struct.pack('<i',-2**31))),('planes',mutate(b,26,b'\2')),('depth',mutate(b,28,b'\x18\x01')),('compression',mutate(b,30,b'\1')),('offset',mutate(b,10,struct.pack('<I',55))),('len',mutate(b,2,struct.pack('<I',len(b)+1))),('image-size',mutate(b,34,struct.pack('<I',1))),('masks',mutate(bitfield,54,b'\xff'*4)),('pal-count',mutate(palette,46,struct.pack('<I',17))),('pal-index',mutate(palette,54+7*4,b'\xf0')),('giant',mutate(b,18,struct.pack('<I',0xffffffff))),('concat-bad',b+b[:-1])]:
 for n in (1,53,65536):
  r=subprocess.run([a.candidate,'bmp-parse69',str(n)],input=q,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append([label,n])
print(json.dumps(dict(profile='Windows BMP 40-byte DIB BI_RGB 1/4/8/16/24/32bpp, canonical 444/565 masks, top-down/bottom-up, partial palette, 4096 geometry 32MiB frame cap, concatenated frames; no RLE, OS/2 or V4/V5',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
