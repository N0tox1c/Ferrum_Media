"""Cross-read type0 WBMP binary Gray8 preserving 1=white; pinned FFmpeg9.1."""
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
for w,h in [(1,1),(3,2),(17,19),(127,3),(128,3),(255,2),(4096,1),(2,128),(129,7)]:
    raw=bytes(255 if (i+i//w)%3==1 else 0 for i in range(w*h))
    # Supply monob directly to reference encoder, preserving all row-tail
    # bits as zero and avoiding unrelated dithering/threshold operations.
    stride=(w+7)//8; packed=bytearray(stride*h)
    for y in range(h):
      for x in range(w):
        if raw[y*w+x]:packed[y*stride+x//8]|=128>>(x%8)
    def cand(op,data):return run([a.candidate,'video-'+op,'wbmp','gray',str(w),str(h)],data)
    native=cand('encode',raw)
    ref=run(common+['-f','rawvideo','-pix_fmt','monob','-s',f'{w}x{h}','-i','pipe:0','-frames:v','1','-c:v','wbmp','-f','image2pipe','pipe:1'],bytes(packed))
    if native!=ref or cand('decode',ref)!=raw:raise RuntimeError('wire mismatch')
    ref_read=run(common+['-f','image2pipe','-frame_size',str(len(native)),'-c:v','wbmp','-i','pipe:0','-frames:v','1','-pix_fmt','gray','-f','rawvideo','pipe:1'],native)
    if ref_read!=raw:raise RuntimeError('pixel mismatch')
    cases.append({'width':w,'height':h,'samples_per_direction':len(raw),'wire_sha256':hashlib.sha256(native).hexdigest(),'raster_sha256':hashlib.sha256(raw).hexdigest()})
rejected=[]
for label,wire in [('overlong-width',b'\0\0\x80\x01\x01\0'),('long-varint',b'\0\0\x81\x81\x01\x01\0'),('zero-width',b'\0\0\0\x01\0'),('excessive-height',b'\0\0\x01\xa0\x01\0'),('extension',b'\0\1\1\1\0'),('wrong-type',b'\1\0\1\1\0'),('trailing',b'\0\0\1\1\0\0'),('truncated',b'\0\0\1\1')]:
    r=subprocess.run([a.candidate,'video-decode','wbmp','gray','1','1'],input=wire,capture_output=True,timeout=30)
    if r.returncode==0 or r.stdout:raise RuntimeError('invalid WBMP accepted: '+label)
    rejected.append(label)
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'reference_version':version,'passed':len(cases),'cases':cases,'rejected':rejected},indent=2))
