import os,sys,pathlib,subprocess,random,hashlib,io,json
from PIL import Image
here=pathlib.Path(__file__).parent
ff=here.parent/'ferrum-qualification-downloads/reference-rebuilt/ffmpeg'
cli=here/'target/debug/fm-codec-fixture'
def h(b):return hashlib.sha256(b).hexdigest()
def run(cmd,b=b'',success=True):
 p=subprocess.run(cmd,input=b,capture_output=True,timeout=12)
 if success:assert p.returncode==0,(cmd,p.stderr[:500])
 else:assert p.returncode and not p.stdout,(cmd,p.returncode)
 return p.stdout
def native(op,pix,w,h,b,ok=True):return run([cli,op,'gif',pix,str(w),str(h)],b,ok)
def ffdecode(g):
 return run([ff,'-v','error','-f','gif','-i','pipe:0','-frames:v','1','-c:v','rawvideo','-pix_fmt','bgra','-threads:v','1','-f','rawvideo','pipe:1'],g)
def profile(g):
 # Independent bitstream walk for evidence of width transitions and clears.
 off=13+(3*(2<<(g[10]&7)) if g[10]&128 else 0)
 while g[off]==0x21:
  off+=2
  while g[off]: off+=g[off]+1
  off+=1
 assert g[off]==44
 off+=10+(3*(2<<(g[off+9]&7)) if g[off+9]&128 else 0)
 m=g[off];off+=1;b=bytearray()
 while g[off]:n=g[off];b.extend(g[off+1:off+1+n]);off+=1+n
 clear=1<<m;end=clear+1;next=end+1;w=m+1;bits=0;prev=False;peak=w;clears=0
 while True:
  c=(int.from_bytes(b[bits//8:bits//8+3],'little')>>(bits%8))&((1<<w)-1);bits+=w
  if c==clear:next=end+1;w=m+1;prev=False;clears+=1;continue
  if c==end:break
  assert c<next or (c==next and prev)
  if prev and next<4096:
   next+=1
   if next==1<<w and w<12:w+=1
  peak=max(peak,w);prev=True
 return dict(peak_code_bits=peak,clears=clears,eoi_bits_mod8=bits%8,whole_pad_hex=bytes(b[(bits+7)//8:]).hex())
recs=[]
for w,hh,ncolors in [(1,1,1),(3,7,2),(7,5,4),(12,4,8),(33,33,16),(63,15,32),(25,67,64),(31,19,128),(256,256,256)]:
 rng=random.Random(w*235+hh)
 palette=[(i,(i*31+77)%256,i^189) for i in range(ncolors)]
 indexes=bytes(rng.randrange(ncolors) for _ in range(w*hh))
 rgb=b''.join(bytes(palette[i]) for i in indexes)
 rgba=b''.join(bytes((*palette[i],255)) for i in indexes)
 bgra=b''.join(bytes((*palette[i][::-1],255)) for i in indexes)
 for pix,raw in [('rgb24',rgb),('rgba',rgba)]:
  g=native('video-encode',pix,w,hh,raw)
  assert Image.open(io.BytesIO(g)).convert('RGBA').tobytes()==rgba
  assert ffdecode(g)==bgra
  recs.append(dict(direction='native-to-Pillow+FFmpeg91',fmt=pix,w=w,h=hh,ncolors=ncolors,gif_sha=h(g),rgb_sha=h(rgb),**profile(g)))
 p=Image.frombytes('P',(w,hh),indexes)
 p.putpalette(bytes(c for row in palette for c in row)+bytes(3*(256-ncolors)))
 for inter in [False,True]:
  fp=io.BytesIO();p.save(fp,format='GIF',optimize=False,interlace=inter)
  for pix,raw in [('rgb24',rgb),('rgba',rgba)]:
   assert native('video-decode',pix,w,hh,fp.getvalue())==raw
   recs.append(dict(direction='Pillow-to-native',interlace_requested=inter,fmt=pix,w=w,h=hh,ncolors=ncolors,gif_sha=h(fp.getvalue()),rgb_sha=h(rgb)))
 # Native GIF decoder agrees with original bytes on known reference-gray pixels
 g=run([ff,'-v','error','-f','rawvideo','-pix_fmt','gray','-s',f'{w}x{hh}','-i','pipe:0','-c:v','gif','-pix_fmt','gray','-frames:v','1','-gifflags','-offsetting-transdiff','-loop','-1','-final_delay','0','-f','gif','pipe:1'],indexes)
 grayrgb=b''.join(bytes([k])*3 for k in indexes)
 assert native('video-decode','rgb24',w,hh,g)==grayrgb
 recs.append(dict(direction='FFmpeg91-to-native',fmt='rgb24',w=w,h=hh,ncolors=ncolors,gif_sha=h(g),rgb_sha=h(grayrgb),**profile(g)))
# Pillow optional data and semantic negatives: no partial images on stdout.
p=Image.frombytes('P',(2,1),b'\x00\x01');p.putpalette(bytes([0,0,0,255,255,255]))
for kw in [dict(transparency=0),dict(duration=100),dict(comment=b'note'),dict(loop=0),dict(disposal=2)]:
 fp=io.BytesIO();p.save(fp,format='GIF',**kw);native('video-decode','rgb24',2,1,fp.getvalue(),False)
neg=run([ff,'-v','error','-f','rawvideo','-pix_fmt','gray','-s','2x1','-i','pipe:0','-c:v','gif','-frames:v','1','-f','gif','pipe:1'],b'\x01\x02')
native('video-decode','rgb24',2,1,neg,False)
from collections import Counter
(here/'oracle.json').write_text(json.dumps({'ffmpeg':run([ff,'-version']).decode().splitlines()[0],'pillow':Image.__version__,'ok':len(recs),'negatives':6,'cases':recs},indent=1)+'\n')
print(Counter(r['direction'] for r in recs),'negative rejects: 6, PASS')
