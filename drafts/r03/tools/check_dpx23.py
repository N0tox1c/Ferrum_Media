"""Cross-read native Gray8 RGB24 RGBA8 DPX 8-bit against pinned FFmpeg 9.1."""
import argparse, hashlib, json, pathlib, subprocess
p=argparse.ArgumentParser()
for k in ('candidate','ffmpeg','candidate-sha','ffmpeg-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(p):return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()
pin='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
if sha(a.ffmpeg)!=pin or a.ffmpeg_sha!=pin or sha(a.candidate)!=a.candidate_sha:raise SystemExit('binary hash mismatch')
def run(argv,b=b''):
    r=subprocess.run(argv,input=b,capture_output=True,timeout=30)
    if r.returncode:raise RuntimeError(r.stderr.decode(errors='replace'))
    return r.stdout
common=[a.ffmpeg,'-nostdin','-v','error']
version=run([a.ffmpeg,'-version']).decode().splitlines()[0]
if not version.startswith('ffmpeg version 9.1 '):raise RuntimeError(version)
cases=[]
for fmt,c in [('gray',1),('rgb24',3),('rgba',4)]:
    for w,h,kind in [(1,1,'ramp'),(41,7,'ramp'),(255,2,'flat'),(256,2,'flat'),(513,3,'runs'),(4096,1,'runs')]:
        raw=bytearray()
        for y in range(h):
            for x in range(w):
                v={'ramp':x*13+y*37,'flat':76,'runs':(x//67)*11+y*23}[kind]
                raw.extend((v+j*59)&255 for j in range(c))
        def cand(op,data):return run([a.candidate,'video-'+op,'dpx',fmt,str(w),str(h)],data)
        ferrum=cand('encode',raw)
        reference=run(common+['-f','rawvideo','-pix_fmt',fmt,'-s',f'{w}x{h}','-i','pipe:0','-frames:v','1','-c:v','dpx','-f','image2pipe','pipe:1'],raw)
        if cand('decode',reference)!=raw:raise RuntimeError('reference -> candidate pixel mismatch')
        decoded=run(common+['-f','image2pipe','-frame_size',str(len(ferrum)),'-c:v','dpx','-i','pipe:0','-frames:v','1','-pix_fmt',fmt,'-f','rawvideo','pipe:1'],ferrum)
        if decoded!=raw:raise RuntimeError('candidate -> reference pixel mismatch')
        # Convert canonical header words only; 8-bit pixel data is endian-independent.
        be=bytearray(reference);be[:4]=b'SDPX'
        for off in (4,16,20,24,660,772,776,780,808,812,816,1632):
            be[off:off+4]=be[off:off+4][::-1]
        for off in (768,770,804,806):
            be[off:off+2]=be[off:off+2][::-1]
        if cand('decode',be)!=raw:raise RuntimeError('SDPX read mismatch')
        be_decoded=run(common+['-f','image2pipe','-frame_size',str(len(be)),'-c:v','dpx','-i','pipe:0','-frames:v','1','-pix_fmt',fmt,'-f','rawvideo','pipe:1'],be)
        if be_decoded!=raw:raise RuntimeError('SDPX oracle mismatch')

        cases.append({'fmt':fmt,'size':[w,h],'pattern':kind,'bytes_per_direction':len(raw),'wire_identical':ferrum==reference,'big_endian_header_verified':True,'raster_sha256':hashlib.sha256(raw).hexdigest()})
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'reference_version':version,'passed':len(cases),'cases':cases},indent=2))
