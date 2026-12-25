"""Nonanimated WebP RIFF framing vs pinned FFprobe 9.1; Pillow generates fixtures."""
import argparse,hashlib,io,json,subprocess,struct
from PIL import Image,features
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,data=b''):return subprocess.check_output(cmd,input=data,stderr=subprocess.PIPE,timeout=60)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
def picture(w,h,mode,lossless,seed):
 c=len(mode);raw=bytes((17*x+31*y+50*k+seed*(k+3))%256 for y in range(h) for x in range(w) for k in range(c))
 f=io.BytesIO();Image.frombytes(mode,(w,h),raw).save(f,'WEBP',lossless=lossless,quality=80,method=4);return f.getvalue()
def riff(b):return b'RIFF'+struct.pack('<I',4+len(b))+b'WEBP'+b
def chunk(tag,b):return tag+struct.pack('<I',len(b))+b+(b'\0' if len(b)%2 else b'')
cases=[];reject=[];saved=[]
for w,h in ((13,19),(32,30),(97,71)):
 for mode,loss,form in (('RGB',False,0),('RGB',True,1),('RGBA',True,1),('RGBA',False,2)):
  frames=[picture(w,h,mode,loss,i*53) for i in range(3)];wire=b''.join(frames)
  assert all(f[12:16]==[b'VP8 ',b'VP8L',b'VP8X'][form] for f in frames)
  meta=json.loads(run([a.ffprobe,'-v','error','-f','webp_pipe','-show_packets','-show_streams','-show_entries','packet=size,flags,data_hash:stream=width,height','-show_data_hash','SHA256','-of','json','pipe:0'],wire))
  assert (meta['streams'][0]['width'],meta['streams'][0]['height'])==(w,h)
  assert [(int(q['size']),q['flags'],q['data_hash']) for q in meta['packets']]==[(len(f),'K__','SHA256:'+sha(f)) for f in frames]
  expected=b''.join(struct.pack('<IIIB',len(f),w,h,form)+f for f in frames)
  for n in (1,7,12,128,4096,65536):
   got=run([a.candidate,'webp-parse62',str(n)],wire);assert got==expected
   cases.append([w,h,mode,loss,form,n,len(frames),sha(got)])
  saved.append(frames[0])
b,l,_,x=saved[:4]
bad_pad=riff(chunk(b'VP8L',l[20:20+struct.unpack('<I',l[16:20])[0]]))
if len(bad_pad)%2==0 and struct.unpack('<I',bad_pad[16:20])[0]%2==0:bad_pad=riff(chunk(b'VP8L',bad_pad[20:]+b'x'))
for label,wire in [('empty',b''),('truncated',b[:-1]),('tail',b+b'x'),('junk-between',b+b'x'+b),('signature',b'x'+b[1:]),('type',b[:8]+b'WEPB'+b[12:]),('riff-length',b[:4]+struct.pack('<I',7)+b[8:]),('chunk-length',b[:16]+struct.pack('<I',0)+b[20:]),('vp8-sync',b[:23]+b'\0'+b[24:]),('vp8-inter',b[:20]+bytes([b[20]|1])+b[21:]),('vp8l-sig',l[:20]+b'\0'+l[21:]),('vp8l-version',l[:24]+bytes([l[24]|0x20])+l[25:]),('nonzero-pad',bad_pad[:-1]+b'\x01'),('extra-chunk',riff(b[12:]+chunk(b'EXIF',b'x'))),('form-change',b+l),('geometry-change',b+saved[-4]),('animation-flag',x[:20]+bytes([x[20]|2])+x[21:]),('alpha-flag',x[:20]+b'\0'+x[21:]),('canvas-mismatch',x[:24]+bytes([x[24]^1])+x[25:]),('alpha-reserved',x[:38]+bytes([x[38]|0x80])+x[39:]),('oversize',b[:4]+struct.pack('<I',8<<20)+b[8:])]:
 for n in (7,65536):
  r=subprocess.run([a.candidate,'webp-parse62',str(n)],input=wire,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append([label,n])
print(json.dumps(dict(profile='fixed form/geometry WebP simple VP8/VP8L or VP8X alpha-only ALPH+VP8, strict chunk extent/padding and frame headers; no animation, metadata, entropy or timing',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject,pillow=Image.__version__,libwebp=features.version('webp'))))
