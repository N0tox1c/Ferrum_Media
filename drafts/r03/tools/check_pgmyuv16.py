"""Cross-read 8-bit even YUV420p PGMYUV using pinned FFmpeg 9.1."""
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
fmt='yuv420p'
for w,h in [(2,2),(18,20),(26,4),(160,96)]:
    raw=bytes((i*37+i//4*17+10)%256 for i in range(w*h*3//2))
    def cand(op,data):return run([a.candidate,'video-'+op,'pgmyuv',fmt,str(w),str(h)],data)
    native=cand('encode',raw)
    ref=run(common+['-f','rawvideo','-pixel_format',fmt,'-video_size',f'{w}x{h}','-i','pipe:0','-frames:v','1','-c:v','pgmyuv','-f','image2pipe','pipe:1'],raw)
    native_read=cand('decode',ref)
    ref_read=run(common+['-f','image2pipe','-frame_size',str(len(native)),'-c:v','pgmyuv','-i','pipe:0','-frames:v','1','-pix_fmt',fmt,'-f','rawvideo','pipe:1'],native)
    for op,actual in [('native-decodes-reference',native_read),('reference-decodes-native',ref_read)]:
       if actual!=raw:raise RuntimeError('pixel mismatch '+fmt+' '+op)
       cases.append({'fmt':fmt,'width':w,'height':h,'operation':op,'components':len(raw),'raster_sha256':hashlib.sha256(raw).hexdigest()})
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'reference_version':version,'passed':len(cases),'cases':cases},indent=2))
