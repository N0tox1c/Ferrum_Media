"""Cross-read native RGB24 and RGBA8 Vizrt VBN v3 RAW against pinned FFmpeg 9.1."""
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
for fmt,c in [('rgb24',3),('rgba',4)]:
    for w,h,kind in [(1,1,'ramp'),(41,7,'ramp'),(255,2,'flat'),(256,2,'flat'),(513,3,'runs'),(4096,1,'runs')]:
        raw=bytearray()
        for y in range(h):
            for x in range(w):
                v={'ramp':x*13+y*37,'flat':76,'runs':(x//67)*11+y*23}[kind]
                raw.extend((v+j*59)&255 for j in range(c))
        def cand(op,data):return run([a.candidate,'video-'+op,'vbn',fmt,str(w),str(h)],data)
        ferrum=cand('encode',raw)
        reference=run(common+['-f','rawvideo','-pix_fmt',fmt,'-s',f'{w}x{h}','-i','pipe:0','-frames:v','1','-c:v','vbn','-format','raw','-f','image2pipe','pipe:1'],raw)
        if ferrum!=reference:raise RuntimeError('canonical VBN wire mismatch')
        if cand('decode',reference)!=raw:raise RuntimeError('reference -> candidate pixel mismatch')
        decoded=run(common+['-f','image2pipe','-frame_size',str(len(ferrum)),'-c:v','vbn','-i','pipe:0','-frames:v','1','-pix_fmt',fmt,'-f','rawvideo','pipe:1'],ferrum)
        if decoded!=raw:raise RuntimeError('candidate -> reference pixel mismatch')
        cases.append({'fmt':fmt,'size':[w,h],'pattern':kind,'bytes_per_direction':len(raw),'wire_identical':ferrum==reference,'raster_sha256':hashlib.sha256(raw).hexdigest()})
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'reference_version':version,'passed':len(cases),'cases':cases},indent=2))
