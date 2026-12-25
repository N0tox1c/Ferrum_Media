"""GIF89a/87a single logical screen still/animation framing vs pinned FFprobe."""
import argparse,hashlib,io,json,subprocess,struct
from PIL import Image
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,data=b''):return subprocess.check_output(cmd,input=data,stderr=subprocess.PIPE,timeout=60)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
cases=[];reject=[];saved=[]
for w,h in ((13,19),(32,30),(97,71)):
 for animated,disposal,trans in ((False,0,False),(True,1,False),(True,2,True),(True,3,True)):
  imgs=[]
  for j in range(3 if animated else 1):
   # Fixed 8-color palette with a moving patch to make delta rectangles.
   raw=bytes((2+(x//5+y//5)%5) if not (j+1<=x<j+6 and 2<=y<7) else (1+j)%2 for y in range(h) for x in range(w))
   im=Image.frombytes('P',(w,h),raw);im.putpalette([v for i in range(256) for v in ((i*29)%256,(i*73)%256,(i*137)%256)]);imgs.append(im)
  f=io.BytesIO();kwargs=dict(save_all=True,append_images=imgs[1:],loop=2,duration=[100,120,140],disposal=disposal,optimize=True) if animated else {}
  if trans:kwargs['transparency']=0
  imgs[0].save(f,'GIF',**kwargs);wire=f.getvalue()
  meta=json.loads(run([a.ffprobe,'-v','error','-f','gif_pipe','-show_packets','-show_streams','-show_entries','packet=size,flags,data_hash:stream=width,height','-show_data_hash','SHA256','-of','json','pipe:0'],wire))
  assert (meta['streams'][0]['width'],meta['streams'][0]['height'])==(w,h)
  assert len(meta['packets'])==len(imgs);pos=0;expected=b''
  for i,q in enumerate(meta['packets']):
   n=int(q['size']);v=wire[pos:pos+n];assert sha(v)==q['data_hash'].split(':')[1] and q['flags']==('K__' if i==0 else '___')
   expected+=struct.pack('<IHHB',n,w,h,int(i==0))+v;pos+=n
  assert pos==len(wire)
  for n in (1,7,13,128,4096,65536):
   got=run([a.candidate,'gif-parse66',str(n)],wire);assert got==expected
   cases.append([w,h,animated,disposal,trans,n,len(imgs),sha(got)])
  saved.append(wire)
b=saved[0];a0=saved[1]
table=3*(2<<(b[10]&7));img=13+table;local=3*(2<<(b[img+9]&7)) if b[img+9]&128 else 0;lzw=img+10+local
for label,wire in [('empty',b''),('truncated',b[:-1]),('tail',b+b'x'),('concat',b+b),('prefix',b'x'+b[1:]),('width',b[:6]+b'\0\0'+b[8:]),('global-table',b[:10]+bytes([b[10]&127])+b[11:]),('aspect',b[:12]+b'\1'+b[13:]),('comment',b[:img]+b'\x21\xfe\x01x\0'+b[img:]),('plain-text',b[:img]+b'\x21\x01'+b[img:]),('bad-rect',b[:img+5]+b'\xff\xff'+b[img+7:]),('empty-lzw',b[:lzw+1]+b'\0\x3b'),('lzw-code',b[:lzw]+b'\1'+b[lzw+1:]),('gce-reserved',a0.replace(b'\x21\xf9\x04',b'\x21\xf9\x05',1)),('no-trailer',a0[:-1]),('bad-loop',a0.replace(b'NETSCAPE2.0',b'NETSCAPE2.1',1))]:
 for n in (1,7,65536):
  r=subprocess.run([a.candidate,'gif-parse66',str(n)],input=wire,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append([label,n])
print(json.dumps(dict(profile='GIF87a/GIF89a one logical screen, still and animation, palettes/GCE/initial Netscape loop/image rectangles/LZW subblock framing; trailer final, first key only; no entropy or timing',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject,pillow=Image.__version__)))
