import os,random,subprocess,sys,io,hashlib,json
from PIL import Image
from pathlib import Path
wdir=Path(__file__).parent
ff=Path(os.environ['REF']); driver=Path(os.environ['CANDIDATE']);cli=os.environ.get('CLI')=='1'
def run(cmd,b):
 p=subprocess.run(list(map(str,cmd)),input=b,capture_output=True,timeout=60)
 if p.returncode!=0: raise ValueError(f'{cmd} {p.stderr[:500]}')
 return p.stdout
def digest(b):return hashlib.sha256(b).hexdigest()
def decode(j,fmt,w,h,tag):
 native=run([driver,'video-decode','mjpeg','gray' if fmt=='gray' else 'yuv'+fmt+'p',w,h] if cli else [driver,fmt,w,h],j)
 ref=run([ff,'-v','error','-f','mjpeg','-i','pipe:0','-frames:v',1,'-pix_fmt','gray' if fmt=='gray' else 'yuvj'+fmt+'p','-threads',1,'-f','rawvideo','pipe:1'],j)
 assert len(native)==len(ref),(len(native),len(ref))
 diffs=[abs(x-y) for x,y in zip(native,ref)];mx=max(diffs);rms=(sum(x*x for x in diffs)/len(diffs))**.5
 if mx>1 or (len(ref)>=256 and rms>0.3): raise ValueError((tag,w,h,fmt,mx,rms))
 return dict(tag=tag,dims=[w,h],format=fmt,bytes=len(ref),max_error=mx,rms=rms,reference_sha256=digest(ref),coded_sha256=digest(j))
cases=[]
for w,h in [(1,1),(9,17),(17,31),(47,35),(65,67),(257,19)]:
 rng=random.Random(43+w+h)
 gray=bytes(rng.randrange(256) for _ in range(w*h));color=bytes(rng.randrange(256) for _ in range(w*h*3))
 for fmt,mode,raw,sub in [('gray','L',gray,0),('444','RGB',color,0),('422','RGB',color,1),('420','RGB',color,2)]:
  for opt in [dict(quality=31),dict(quality=96,optimize=True),dict(quality=78,restart_marker_blocks=2)]:
   p=io.BytesIO();Image.frombytes(mode,(w,h),raw).save(p,format='JPEG',subsampling=sub,**opt)
   cases.append(decode(p.getvalue(),fmt,w,h,'Pillow '+str(opt)))
  if fmt!='gray':
   sx=1 if fmt=='444' else 2;sy=2 if fmt=='420' else 1
   planes=bytes(rng.randrange(256) for _ in range(w*h+2*((w+sx-1)//sx)*((h+sy-1)//sy)))
   for mode in ('default','optimal'):
    jpeg=run([ff,'-v','error','-f','rawvideo','-pix_fmt','yuvj'+fmt+'p','-s',f'{w}x{h}','-i','pipe:0','-threads',1,'-frames:v',1,'-c:v','mjpeg','-flags','+bitexact','-huffman',mode,'-q:v',3,'-f','image2pipe','pipe:1'],planes)
    cases.append(decode(jpeg,fmt,w,h,'FFmpeg9.1 '+mode))
report=dict(cases=cases,total=len(cases),total_samples=sum(c['bytes'] for c in cases),max_error=max(c['max_error'] for c in cases),worst_case_rms=max(c['rms'] for c in cases),ffmpeg_sha256=digest(ff.read_bytes()),candidate_sha256=digest(driver.read_bytes()))
print(json.dumps(report,indent=2))
