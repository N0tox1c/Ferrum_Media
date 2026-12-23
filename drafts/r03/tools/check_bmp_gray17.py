"""Cross-read exact BI_RGB 8-bit Gray8 identity palette with pinned FFmpeg 9.1."""
import argparse,hashlib,json,pathlib,subprocess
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
fmt='gray'
for w,h in [(1,1),(17,19),(24,3),(256,3)]:
    raw=bytes((i*37+i//4*17+10)%256 for i in range(w*h))
    def cand(op,data):return run([a.candidate,'video-'+op,'bmp',fmt,str(w),str(h)],data)
    native=cand('encode',raw)
    ref=run(common+['-f','rawvideo','-pixel_format',fmt,'-video_size',f'{w}x{h}','-i','pipe:0','-frames:v','1','-c:v','bmp','-f','image2pipe','pipe:1'],raw)
    ref_read=run(common+['-f','image2pipe','-frame_size',str(len(native)),'-c:v','bmp','-i','pipe:0','-frames:v','1','-pix_fmt','pal8','-f','rawvideo','pipe:1'],native)
    if ref_read[len(raw):]!=b''.join(bytes([i,i,i,255]) for i in range(256)):raise RuntimeError('reference palette mismatch')
    ref_read=ref_read[:len(raw)]
    for op,actual in [('native-decodes-reference',cand('decode',ref)),('reference-decodes-native',ref_read)]:
       if actual!=raw:raise RuntimeError('pixel mismatch '+op)
       cases.append({'fmt':fmt,'width':w,'height':h,'operation':op,'samples':len(raw),'raster_sha256':hashlib.sha256(raw).hexdigest()})
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'reference_version':version,'passed':len(cases),'cases':cases},indent=2))
