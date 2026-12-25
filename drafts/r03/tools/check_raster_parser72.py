"""DPX and XWD structural packet framing vs pinned independent FFprobe."""
import argparse,hashlib,json,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(cmd,input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
cases=[];reject=[];saved={};saved_dim={}
def oracle(codec,wire,size=None):
 args=[a.ffprobe,'-v','error','-f',codec+'_pipe']
 if size is not None:args+=['-frame_size',str(size)]
 q=json.loads(run(args+['-show_packets','-show_entries','packet=size,flags,data_hash','-show_data_hash','SHA256','-of','json','pipe:0'],wire))
 out=[];pos=0
 for p in q['packets']:
  n=int(p['size']);v=wire[pos:pos+n];assert p['flags']=='K__' and p['data_hash']=='SHA256:'+sha(v);out.append(v);pos+=n
 assert pos==len(wire);return out
for w,h in ((19,13),(32,30),(97,71)):
 for codec,pixlist in [('dpx','gray rgb24 rgba abgr gray16le gray16be rgb48le rgb48be rgba64le rgba64be gbrp10le gbrp10be gbrp12le gbrp12be'),('xwd','gray monow pal8 rgb8 bgr8 rgb4_byte bgr4_byte rgb24 bgr24 bgra rgba argb abgr rgb565le rgb565be rgb555le rgb555be bgr565le bgr565be bgr555le bgr555be')]:
  for pix in pixlist.split():
   raw=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc=size={w}x{h}','-frames:v','2','-pix_fmt',pix,'-c:v',codec,'-threads','1','-f','image2pipe','pipe:1'])
   # DPX pipe default does not reliably split concatenated files in FFmpeg.
   # For symmetric generated sequence, use known equal file size via -frame_size;
   # separately prove independently probing each file without the hint.
   if codec=='dpx':
    size=struct.unpack_from('<I' if raw[:4]==b'XPDS' else '>I',raw,16)[0];assert size*2==len(raw)
    seq=oracle(codec,raw,size);assert all(oracle(codec,v)==[v] for v in seq)
   else:seq=oracle(codec,raw)
   assert len(seq)==2
   expected=b''
   for v in seq:
    if codec=='dpx':
     order=int(v[:4]==b'SDPX');end='>' if order else '<';width,height=struct.unpack_from(end+'II',v,772);depth=v[803];form=v[800]
    else:
     f=struct.unpack_from('>25I',v);width,height,depth,form,order=f[4],f[5],f[11],f[13],f[7]
    assert (width,height)==(w,h)
    expected+=struct.pack('<IIIBBB',len(v),w,h,depth,form,order)+v
   for n in (1,7,99,100,1663,1664,65536):
    got=run([a.candidate,'raster-parse72',codec,str(n)],raw);assert got==expected,(codec,pix,w,h,n)
    cases.append([codec,pix,w,h,n,len(seq),sha(got)])
   saved[(codec,pix)]=seq[0];saved_dim[(codec,pix,w,h)]=seq[0]
# Variable image dimensions/profile per file: independently probed packets.
for codec,pixs in [('dpx',['rgb24','gbrp10be','gray16le']),('xwd',['monow','rgb24','pal8'])]:
 seq=[saved_dim[(codec,p,w,h)] for p,(w,h) in zip(pixs,((19,13),(32,30),(97,71)))];wire=b''.join(seq);exp=b''
 for v in seq:
  assert oracle(codec,v)==[v]
  if codec=='dpx':
   order=int(v[:4]==b'SDPX');w,h=struct.unpack_from(('>' if order else '<')+'II',v,772);depth,form=v[803],v[800]
  else:
   f=struct.unpack_from('>25I',v);w,h,depth,form,order=f[4],f[5],f[11],f[13],f[7]
  exp+=struct.pack('<IIIBBB',len(v),w,h,depth,form,order)+v
 for n in (1,100,65536):
  got=run([a.candidate,'raster-parse72',codec,str(n)],wire);assert got==exp
  cases.append([codec,'mixed',n,sha(got)])
d=saved['dpx','rgb24'];x=saved['xwd','rgb24'];p=saved['xwd','pal8'];q=saved['xwd','rgb4_byte']
def change(b,o,v):return b[:o]+v+b[o+len(v):]
for codec,neg in [('dpx',[('empty',b''),('magic',change(d,0,b'Z')),('version',change(d,9,b'2')),('file-size',change(d,16,struct.pack('<I',len(d)+1))),('offset',change(d,4,struct.pack('<I',1))),('orientation',change(d,768,b'\1')),('elements',change(d,770,b'\2')),('width',change(d,772,bytes(4))),('depth',change(d,803,b'\x0f')),('packing',change(d,804,b'\1')),('compression',change(d,806,b'\1')),('eoi',change(d,816,b'\1')),('truncated',d[:-1]),('tail',d+b'x')]),('xwd',[('empty',b''),('version',change(x,7,b'\1')),('format',change(x,11,b'\1')),('width',change(x,16,bytes(4))),('title-extent',change(x,0,bytes(4))),('title-final',change(x,struct.unpack_from('>I',x)[0]-1,b'x')),('byte-order',change(x,31,b'\2')),('row-pitch',change(x,51,b'\1')),('masks',change(x,56,bytes(4))),('color-count',change(p,76,bytes(4))),('color-index',change(p,struct.unpack_from('>I',p)[0]+3,b'\xff')),('color-flags',change(p,struct.unpack_from('>I',p)[0]+10,b'\0')),('palette-depth-index',change(q,struct.unpack_from('>I',q)[0]+256*12,b'\xff')),('truncated',x[:-1]),('tail',x+b'x')])]:
 for label,v in neg:
  for n in (1,100,65536):
   r=subprocess.run([a.candidate,'raster-parse72',codec,str(n)],input=v,capture_output=True,timeout=10);assert r.returncode and not r.stdout,(codec,label);reject.append([codec,label,n])
print(json.dumps(dict(profile='DPX canonical V1 single unsigned element, 8/10/12/16-bit, both byte orders; XWD v7 canonical ZPixmap mono/gray/palette and truecolor 16/24/32bpp; exact extent, 4096 geometry 32MiB frame cap. DPX oracle equal file extent explicitly supplied when concatenated.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
