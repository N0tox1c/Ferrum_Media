"""JPEG baseline encoder image-quality and independent decoder checks."""
import sys, subprocess, hashlib, io, random, math, json, statistics
from pathlib import Path
from PIL import Image
candidate,ff=map(Path,sys.argv[1:3])
candidate=candidate.resolve();ff=ff.resolve()
if hashlib.sha256(ff.read_bytes()).hexdigest()!='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651':raise ValueError('wrong FFmpeg 9.1 oracle')
def run(args,data):
 p=subprocess.run([str(x) for x in args],input=data,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=60)
 if p.returncode:raise ValueError((p.returncode,p.stderr[:1024]))
 return p.stdout
def metrics(a,b):
 assert len(a)==len(b)
 diff=[abs(x-y) for x,y in zip(a,b)]
 return max(diff),math.sqrt(sum(i*i for i in diff)/len(diff))
def pixels(w,h,p,typ):
 rng=random.Random(222+p)
 return bytes( (rng.randrange(256) if typ=='noise' else [31,193,118][p] if typ=='flat' else (x*2+y*4+p*27)%256 if typ=='gradient' else [0,255][(x+y+p)%2]) for y in range(h) for x in range(w))
out=[]
for pix,sx,sy in [('gray',1,1),('yuvj444p',1,1),('yuvj422p',2,1),('yuvj420p',2,2)]:
 for w,h in [(1,1),(3,7),(8,8),(9,9),(16,16),(17,19),(32,64),(129,111)]:
  for typ in ['flat','gradient','noise','checker']:
   c=1 if pix=='gray' else 3
   planes=[pixels(w if i==0 else (w+sx-1)//sx,h if i==0 else (h+sy-1)//sy,i,typ) for i in range(c)]
   src=b''.join(planes)
   ipix={'yuvj444p':'yuv444p','yuvj422p':'yuv422p','yuvj420p':'yuv420p'}.get(pix,pix)
   args=([candidate,'video-encode','mjpeg',ipix,w,h] if candidate.name=='fm-codec-fixture' else [candidate,w,h]+([] if c==1 else [pix[4:7]]))
   bit=run(args,src)
   assert bit[:2]==b'\xff\xd8' and bit[-2:]==b'\xff\xd9'
   dec=run([ff,'-v','error','-f','mjpeg','-i','pipe:0','-frames:v','1','-c:v','rawvideo','-pix_fmt',pix,'-threads','1','-f','rawvideo','pipe:1'],bit)
   mx,rms=metrics(src,dec)
   assert mx<=30 and rms<=6.5,(pix,w,h,typ,mx,rms)
   img=Image.open(io.BytesIO(bit))
   if c==3: img.draft('YCbCr',(w,h))
   img.load()
   assert img.size==(w,h)
   if c==1:
    pp=img.tobytes();assert metrics(pp,dec)[0]<=2
   else:
    assert img.mode=='YCbCr'
    yy=img.getchannel(0).tobytes()
    # Chroma interpolators need not match; the luma plane is always at full res.
    assert metrics(yy,dec[:w*h])[0]<=2
    if sx==sy==1:
     pp=b''.join(img.getchannel(k).tobytes() for k in range(3))
     assert metrics(pp,dec)[0]<=2
   out.append({'pix':pix,'size':[w,h],'pattern':typ,'coded_len':len(bit),'sha256':hashlib.sha256(bit).hexdigest(),'max_error':mx,'rms_error':rms})
print(json.dumps({'candidate_sha256':hashlib.sha256(candidate.read_bytes()).hexdigest(),'cases':len(out),'max_error':max(o['max_error'] for o in out),'max_rms_error':max(o['rms_error'] for o in out),'details':out},indent=2))
