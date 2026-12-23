"""Decode 8-bit indexed PNG to straight RGBA8; FFmpeg 9.1 pinned PNG/zlib oracle.
No compositor; preserves color even when alpha is zero."""
import argparse,hashlib,json,pathlib,subprocess,struct,zlib
p=argparse.ArgumentParser()
for key in ['candidate','ffmpeg','candidate-sha','ffmpeg-sha']:p.add_argument('--'+key,required=True)
a=p.parse_args()
def sha(p):return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()
pin='5669c5ca7d6a3143a68f44ea261c2f0e5c19a1d2cb6d9484f28df5c5901b491a'
if sha(a.ffmpeg)!=pin or a.ffmpeg_sha!=pin or sha(a.candidate)!=a.candidate_sha:raise SystemExit('binary hash mismatch')
def run(argv,b=b''):
    r=subprocess.run(argv,input=b,capture_output=True,timeout=30)
    if r.returncode:raise RuntimeError(r.stderr.decode(errors='replace'))
    return r.stdout
version=run([a.ffmpeg,'-version']).decode().splitlines()[0]
if not version.startswith('ffmpeg version 9.1 '):raise RuntimeError(version)
common=[a.ffmpeg,'-nostdin','-v','error']; cases=[]
def compare(w,h,packet,raw,label):
    decoded=run([a.candidate,'video-decode','png','rgba',str(w),str(h)],packet)
    ref=run(common+['-f','image2pipe','-c:v','png','-i','pipe:0','-frames:v','1','-pix_fmt','rgba','-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'],packet)
    if decoded!=raw or ref!=raw:raise RuntimeError('indexed palette mismatch '+label)
    cases.append({'width':w,'height':h,'operation':label,'components':len(raw),'raster_sha256':hashlib.sha256(raw).hexdigest()})
for transparent in [False,True]:
 palette=[(i*7%256,255-i,i,i if transparent else 255) for i in range(256)]
 ffpal=bytes(x for r,g,b,alpha in palette for x in [b,g,r,alpha])
 for w,h in [(1,1),(17,19),(64,13)]:
    idx=bytes((i*37+i//4*17)%256 for i in range(w*h))
    packet=run(common+['-f','rawvideo','-pix_fmt','pal8','-s',f'{w}x{h}','-i','pipe:0','-frames:v','1','-threads','1','-flags:v','+bitexact','-aspect',f'{w}:{h}','-c:v','png','-f','image2pipe','pipe:1'],idx+ffpal)
    raw=bytes(x for i in idx for x in palette[i])
    compare(w,h,packet,raw,'ffmpeg-palette-alpha' if transparent else 'ffmpeg-palette-opaque')
def chunk(tag,b):return struct.pack('>I',len(b))+tag+b+struct.pack('>I',zlib.crc32(tag+b)&0xffffffff)
def independent(idx,pal,t):
    header=struct.pack('>IIBBBBB',len(idx),1,8,3,0,0,0)
    return b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',header)+chunk(b'PLTE',pal)+(chunk(b'tRNS',t) if t is not None else b'')+chunk(b'IDAT',zlib.compress(b'\0'+idx))+chunk(b'IEND',b'')
pal=bytes([100,30,20,1,2,3]);idx=b'\0\1\0'
compare(3,1,independent(idx,pal,b'\0'),bytes([100,30,20,0,1,2,3,255,100,30,20,0]),'independent-short-trns')
compare(3,1,independent(idx,pal,None),bytes([100,30,20,255,1,2,3,255,100,30,20,255]),'independent-short-palette')
rejected=[]
for label,packet in [
 ('index-out-of-range',independent(b'\0\2\0',pal,None)),
 ('nontriplet-palette',independent(idx,pal[:5],None)),
 ('alpha-too-long',independent(idx,pal,b'\0\1\2')),
 ('alpha-empty',independent(idx,pal,b''))]:
    r=subprocess.run([a.candidate,'video-decode','png','rgba','3','1'],input=packet,capture_output=True,timeout=30)
    if r.returncode==0 or r.stdout:raise RuntimeError('invalid palette accepted: '+label)
    rejected.append(label)
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'reference_version':version,'passed':len(cases),'cases':cases,'rejected':rejected},indent=2))
