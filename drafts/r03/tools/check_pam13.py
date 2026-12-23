"""Cross-read deterministic P7 fixtures in both directions; only pinned 9.1."""
import argparse, hashlib, json, pathlib, subprocess
p=argparse.ArgumentParser()
p.add_argument('--candidate',required=True)
p.add_argument('--ffmpeg',required=True)
p.add_argument('--candidate-sha',required=True)
p.add_argument('--ffmpeg-sha',required=True)
args=p.parse_args()
def sha(path):
    return hashlib.sha256(pathlib.Path(path).read_bytes()).hexdigest()
oracle=sha(args.ffmpeg)
if sha(args.candidate)!=args.candidate_sha or oracle!=args.ffmpeg_sha:
    raise SystemExit('binary SHA-256 mismatch')
if oracle!='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651':
    raise SystemExit('unqualified reference SHA-256')
def run(argv,data):
    r=subprocess.run(argv,input=data,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=20,check=False)
    if r.returncode: raise RuntimeError(r.stderr.decode(errors='replace'))
    return r.stdout
version=run([args.ffmpeg,'-version'],b'').decode().splitlines()[0]
if not version.startswith('ffmpeg version 9.1 '): raise RuntimeError(version)
cases=[]
for fmt,depth in [('gray',1),('rgb24',3),('rgba',4)]:
    for w,h in [(1,1),(17,19)]:
        raw=bytes((i*37+i//4*17+10)%256 for i in range(w*h*depth));common=[args.ffmpeg,'-nostdin','-v','error']
        cand=lambda op,b:run([args.candidate,'video-'+op,'pam',fmt,str(w),str(h)],b)
        oracle_packet=run(common+['-f','rawvideo','-pixel_format',fmt,'-video_size',f'{w}x{h}','-i','pipe:0','-frames:v','1','-c:v','pam','-f','image2pipe','pipe:1'],raw)
        native=cand('encode',raw)
        ref_pixels=run(common+['-f','image2pipe','-c:v','pam','-i','pipe:0','-frames:v','1','-pix_fmt',fmt,'-f','rawvideo','pipe:1'],native)
        for label,actual in [('reference-decodes-native',ref_pixels),('native-decodes-reference',cand('decode',oracle_packet))]:
            if actual!=raw:raise RuntimeError('pixel mismatch')
            cases.append({'fmt':fmt,'width':w,'height':h,'operation':label,'pixels_sha256':hashlib.sha256(actual).hexdigest()})
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':sha(args.candidate),'reference_sha256':oracle,'reference_version':version,'passed':len(cases),'cases':cases},indent=2))
