import os,subprocess,hashlib,random,json,sys
from pathlib import Path
w=Path(__file__).parent
ff=Path.cwd()/'ferrum-qualification-downloads/reference-rebuilt/ffmpeg'
h=lambda b:hashlib.sha256(b).hexdigest()
assert h(ff.read_bytes())=='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
def call(args,raw):return subprocess.run(list(map(str,args)),input=raw,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True,timeout=20).stdout
real=len(sys.argv)>1
tool=Path(sys.argv[1]) if real else w/'direct'
def rust(action,W,H,c,raw):
  return call([tool,'video-'+action,'qoi','rgb24' if c==3 else 'rgba',W,H] if real else [tool,action,W,H,c],raw)
cases=[]
for W,H in [(1,1),(63,2),(17,19),(128,8)]:
 for c,pix in [(3,'rgb24'),(4,'rgba')]:
  r=random.Random(137*W+c); p=bytearray(); last=bytes([0,0,0,255][:c]); palette=([0,0,0,0],[1,2,3,7],[254,0,255,255],[128,2,127,255])
  for i in range(W*H):
    if i<62 or i%13==0: q=last
    elif i%7<3:q=bytes(palette[i%4][:c])
    else:q=r.randbytes(c)
    p.extend(q);last=q
  native=rust('encode',W,H,c,p)
  ext=call([ff,'-v','error','-f','image2pipe','-c:v','qoi','-i','pipe:0','-frames:v','1','-pix_fmt',pix,'-f','rawvideo','pipe:1'],native)
  assert ext==p,(W,H,c,'upstream decode')
  official=call([ff,'-v','error','-f','rawvideo','-pix_fmt',pix,'-s',f'{W}x{H}','-i','pipe:0','-frames:v','1','-c:v','qoi','-pix_fmt',pix,'-f','image2pipe','pipe:1'],p)
  assert rust('decode',W,H,c,official)==p,(W,H,c,'native decode')
  cases.append({'size':[W,H],'channels':c,'pixel_bytes':len(p),'pixels_sha':h(p),'ffmpeg_qoi_sha':h(official),'rust_qoi_sha':h(native)})
result={'result':'PASS','scope':'QOI rgb24/rgba8 colorspace0; exact pixels both directions, no compressed-byte parity','driver':str(tool),'driver_sha':h(tool.read_bytes()),'reference_sha':h(ff.read_bytes()),'cases':cases}
name='catalog-cross' if real else 'direct-cross';(w/(name+'.json')).write_text(json.dumps(result,indent=2));print(name, len(cases),sum(c['pixel_bytes'] for c in cases))
