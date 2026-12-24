"""Decode 1/4/8-bit BI_RGB and dense BI_RLE8 indexed BMP into exact BGR24.
Pinned FFmpeg9.1 pal8 encoder plus independently constructed indexed fixtures."""
import argparse,hashlib,json,pathlib,subprocess,struct
p=argparse.ArgumentParser()
for key in ['candidate','ffmpeg','candidate-sha','ffmpeg-sha']:p.add_argument('--'+key,required=True)
a=p.parse_args()
def sha(p):return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()
pin='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
if sha(a.ffmpeg)!=pin or a.ffmpeg_sha!=pin or sha(a.candidate)!=a.candidate_sha:raise SystemExit('binary hash mismatch')
def run(argv,b=b''):
    r=subprocess.run(argv,input=b,capture_output=True,timeout=30)
    if r.returncode:raise RuntimeError(r.stderr.decode(errors='replace'))
    return r.stdout
version=run([a.ffmpeg,'-version']).decode().splitlines()[0]
if not version.startswith('ffmpeg version 9.1 '):raise RuntimeError(version)
common=[a.ffmpeg,'-nostdin','-v','error']; cases=[]
def compare(w,h,packet,raw,label):
    decoded=run([a.candidate,'video-decode','bmp','bgr24',str(w),str(h)],packet)
    ref=run(common+['-f','image2pipe','-frame_size',str(len(packet)),'-c:v','bmp','-i','pipe:0','-frames:v','1','-pix_fmt','bgr24','-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'],packet)
    if decoded!=raw or ref!=raw:raise RuntimeError('palette mismatch '+label)
    cases.append({'width':w,'height':h,'operation':label,'components':len(raw),'raster_sha256':hashlib.sha256(raw).hexdigest()})
def palette(n):return [(i*37%256,255-i,i*7%256) for i in range(n)]
pal=palette(256);ffpal=bytes(x for b,g,r in pal for x in [b,g,r,255])
for w,h in [(1,1),(17,19),(258,3)]:
    idx=bytes((i*37+i//4*17)%256 for i in range(w*h))
    packet=run(common+['-f','rawvideo','-pix_fmt','pal8','-s',f'{w}x{h}','-i','pipe:0','-frames:v','1','-c:v','bmp','-f','image2pipe','pipe:1'],idx+ffpal)
    raw=bytes(x for i in idx for x in pal[i]);compare(w,h,packet,raw,'ffmpeg-pal8')
def independent(w,h,bits,compression,pal,raster):
    off=54+len(pal)*4
    return b'BM'+struct.pack('<IHHI',off+len(raster),0,0,off)+struct.pack('<IiiHHIIiiII',40,w,h,1,bits,compression,len(raster),0,0,len(pal),0)+bytes(x for b,g,r in pal for x in [b,g,r,0])+raster
for bits in [1,4,8]:
 pal=palette(1<<bits)
 for top_down in [True,False]:
    w,h=17,5
    rows=[[(x+y*3)%len(pal) for x in range(w)] for y in range(h)]
    raster=b''
    for row in (rows if top_down else rows[::-1]):
      b=bytearray((w*bits+7)//8)
      for x,i in enumerate(row):b[x*bits//8]|=i<<(8-bits-x*bits%8)
      raster+=bytes(b)+bytes((-len(b))%4)
    packet=independent(w,-h if top_down else h,bits,0,pal,raster)
    expected=bytes(x for row in rows for i in row for x in pal[i])
    compare(w,h,packet,expected,f'independent-bi-rgb-{bits}-'+('top' if top_down else 'bottom'))
# Independent dense RLE8, both repeat and odd/even absolute packets, EOL/EOB.
pal=palette(8);w,h=8,3
rows=[[1,1,1,1,2,2,2,2],[0,1,2,3,4,5,6,7],[7,7,7,0,1,2,3,4]]
raster=bytes([3,7,0,5,0,1,2,3,4,0,0,0,0,8,0,1,2,3,4,5,6,7,0,0,4,1,4,2,0,0,0,1])
packet=independent(w,h,8,1,pal,raster)
expected=bytes(x for row in rows for i in row for x in pal[i]);compare(w,h,packet,expected,'independent-rle8')
rejected=[]
for label,wire in [
 ('delta',bytes([0,2,0,0,0,1])),
 ('row-overflow',bytes([9,1,0,1])),
 ('index-out-of-range',bytes([8,8,0,0,0,1])),
 ('incomplete-raster',bytes([8,1,0,1])),
 ('trailing-bytes',raster+b'\0'),
 ('truncated-absolute',bytes([0,5,1,2]))]:
    packet=independent(w,h,8,1,pal,wire)
    r=subprocess.run([a.candidate,'video-decode','bmp','bgr24',str(w),str(h)],input=packet,capture_output=True,timeout=30)
    if r.returncode==0 or r.stdout:raise RuntimeError('invalid indexed packet accepted: '+label)
    rejected.append(label)
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'reference_version':version,'passed':len(cases),'cases':cases,'rejected':rejected},indent=2))
