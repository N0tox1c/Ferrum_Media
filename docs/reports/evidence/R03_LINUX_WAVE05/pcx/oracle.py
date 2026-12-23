import os,sys,pathlib,subprocess,random,hashlib,io,json
from PIL import Image
here=pathlib.Path(__file__).parent.resolve()
ff=here.parent/'ferrum-qualification-downloads/reference-rebuilt/ffmpeg'
cli=here/'target/debug/fm-codec-fixture'
def h(b):return hashlib.sha256(b).hexdigest()
def run(cmd,b=b'',success=True):
 p=subprocess.run(cmd,input=b,capture_output=True,timeout=12)
 if success:assert p.returncode==0,(cmd,p.stderr[:500])
 else:assert p.returncode and not p.stdout,(cmd,p.returncode)
 return p.stdout
def native(op,pix,w,h,b,ok=True):return run([cli,op,'pcx',pix,str(w),str(h)],b,ok)
def ffdecode(g,pix):
 return run([ff,'-v','error','-f','image2pipe','-c:v','pcx','-frame_size',str(len(g)),'-i','pipe:0','-frames:v','1','-c:v','rawvideo','-pix_fmt',pix,'-threads:v','1','-f','rawvideo','pipe:1'],g)
def ffencode(b,w,h,pix):
 return run([ff,'-v','error','-f','rawvideo','-pix_fmt',pix,'-s',f'{w}x{h}','-i','pipe:0','-pix_fmt',pix,'-frames:v','1','-c:v','pcx','-threads:v','1','-f','image2pipe','pipe:1'],b)
records=[];neg=0
for w,hh in [(1,1),(3,3),(4,5),(61,2),(63,4),(64,3),(127,7),(129,11),(257,129)]:
 rng=random.Random(3106+w*hh)
 for pix,mode,bpp in [('gray','L',1),('rgb24','RGB',3)]:
  for typ in ['mixed','runs']:
   raw=rng.randbytes(w*hh*bpp) if typ=='mixed' else bytes((192+(x//71)%64) for x in range(w*hh*bpp))
   g=native('video-encode',pix,w,hh,raw)
   im=Image.open(io.BytesIO(g));assert im.size==(w,hh);assert im.convert(mode).tobytes()==raw
   if pix=='gray':
    # Decode the native pal8 indexes and apply emitted BGRA palette directly.
    # This avoids an unrelated PAL8->Y scale/color conversion in FFmpeg.
    pal=ffdecode(g,'pal8');assert len(pal)==w*hh+1024
    idx,table=pal[:-1024],pal[-1024:]
    assert all(table[4*k:4*k+4]==bytes((k,k,k,255)) for k in range(256))
    assert bytes(table[4*i] for i in idx)==raw
   else:assert ffdecode(g,'rgb24')==raw
   ref=ffencode(raw,w,hh,pix)
   assert native('video-decode',pix,w,hh,ref)==raw
   records.append(dict(dir='native-to-FFmpeg91+Pillow-and-FFmpeg91-to-native',pattern=typ,format=pix,w=w,h=hh,input=h(raw),native=h(g),reference=h(ref)))
 # Additional real, externally-produced nonidentity palettes.
 indices=rng.randbytes(w*hh)
 for neutral in [True,False]:
  pal=[(255-i,255-i,255-i) if neutral else (i,i^23,255-i) for i in range(256)]
  bgra=b''.join(bytes([b,g,r,255]) for r,g,b in pal)
  ref=ffencode(indices+bgra,w,hh,'pal8')
  rgb=b''.join(bytes(pal[i]) for i in indices)
  assert native('video-decode','rgb24',w,hh,ref)==rgb
  if neutral:assert native('video-decode','gray',w,hh,ref)==rgb[::3]
  else:native('video-decode','gray',w,hh,ref,False);neg+=1
  records.append(dict(dir='FFmpeg91-pal8-to-native',neutral=neutral,w=w,h=hh,input=h(rgb),reference=h(ref)))
# Pillow defaults include physical DPI and screen fields. They cannot silently
# disappear. Verify the rejection on unmodified real reference output.
for mode,pix in [('L','gray'),('RGB','rgb24')]:
 p=Image.new(mode,(3,3));f=io.BytesIO();p.save(f,'PCX');native('video-decode',pix,3,3,f.getvalue(),False);neg+=1
(here/'oracle.json').write_text(json.dumps({'ffmpeg':run([ff,'-version']).decode().splitlines()[0],'pillow':Image.__version__,'ok':len(records),'negatives':neg,'cases':records},indent=1)+'\n')
from collections import Counter
print(dict(Counter(r['dir'] for r in records)), 'negative rejects',neg,'PASS')
