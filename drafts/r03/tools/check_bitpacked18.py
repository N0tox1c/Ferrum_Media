"""Cross-read exact native RFC4175 bitpacked YUV422p10LE vs pinned FFmpeg9.1."""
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
common=[a.ffmpeg,'-nostdin','-v','error'];cases=[]
fmt='yuv422p10le'
for w,h in [(2,1),(18,19),(128,32),(1920,1080)]:
    # Periodic tile includes all 10-bit values and changes phase by row.
    tile=b''.join(((i*373)%1024).to_bytes(2,'little') for i in range(4093))
    raw=(tile*(1+w*h*4//len(tile)))[:w*h*4]
    def cand(op,data):return run([a.candidate,'video-'+op,'bitpacked',fmt,str(w),str(h)],data)
    native=cand('encode',raw)
    ref=run(common+['-f','rawvideo','-pixel_format',fmt,'-video_size',f'{w}x{h}','-i','pipe:0','-frames:v','1','-c:v','bitpacked','-threads','1','-f','rawvideo','pipe:1'],raw)
    if native!=ref or cand('decode',ref)!=raw:raise RuntimeError('packed mismatch')
    decoded=run(common+['-f','bitpacked','-pixel_format',fmt,'-video_size',f'{w}x{h}','-i','pipe:0','-frames:v','1','-pix_fmt',fmt,'-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'],native)
    if decoded!=raw:raise RuntimeError('native packed decode mismatch')
    cases.append({'fmt':fmt,'width':w,'height':h,'bytes_each_direction':len(raw),'raw_sha256':hashlib.sha256(raw).hexdigest(),'packet_sha256':hashlib.sha256(native).hexdigest()})
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'reference_version':version,'passed':len(cases),'cases':cases},indent=2))
