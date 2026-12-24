"""Explicit adaptive lossless indexed BMP encoder vs pinned FFmpeg9.1;
default BMP24 remains unchanged. Tests all three BI_RGB palette depths,
dense RLE8, fallback when >256 colors or size tie, exact color lookup."""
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
def color(v):return (v%256, v//256, v*13%256)
vectors=[]
for w,h,k,bits in [(129,3,2,1),(129,3,9,4),(129,3,40,8),(257,5,256,8),(257,2,257,24),(1,1,1,24)]:
    vectors.append((w,h,[i%k for i in range(w*h)],bits,0))
vectors.append((129,3,[3]*387,8,1))
vectors.append((520,3,([1]*300+list(range(10))+[11]*210)*3,8,1))
for w,h,values,bits,compression in vectors:
    raw=bytes(x for v in values for x in color(v))
    native=run([a.candidate,'bmp-indexed-encode',str(w),str(h)],raw)
    canonical=run([a.candidate,'video-encode','bmp','bgr24',str(w),str(h)],raw)
    if struct.unpack_from('<H',canonical,28)[0]!=24 or struct.unpack_from('<I',canonical,30)[0]!=0:
        raise RuntimeError('default BMP24 wire unexpectedly changed')
    actual=(struct.unpack_from('<H',native,28)[0],struct.unpack_from('<I',native,30)[0])
    if actual!=(bits,compression):raise RuntimeError(f'expected {(bits,compression)}, got {actual}')
    if (bits==24 and native!=canonical) or (bits!=24 and len(native)>=len(canonical)):raise RuntimeError('wrong adaptive choice')
    local=run([a.candidate,'video-decode','bmp','bgr24',str(w),str(h)],native)
    ref=run(common+['-f','image2pipe','-frame_size',str(len(native)),'-c:v','bmp','-i','pipe:0','-frames:v','1','-pix_fmt','bgr24','-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'],native)
    if local!=raw or ref!=raw:raise RuntimeError('pixel mismatch')
    cases.append({'width':w,'height':h,'bits':bits,'compression':compression,'colors':len(set(values)),'components':len(raw),'native_bytes':len(native),'canonical_bytes':len(canonical),'raster_sha256':hashlib.sha256(raw).hexdigest()})
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'reference_version':version,'passed':len(cases),'cases':cases},indent=2))
