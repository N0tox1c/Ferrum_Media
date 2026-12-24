"""Cross-check canonical progressive AVUI bytes and MOV oracle decode."""
import argparse,hashlib,json,pathlib,subprocess,tempfile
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
for h in (486,576):
 for kind in ('ramp','flat','lines'):
    w=720;s=w*h
    Y=bytes((i*3+i//w if kind=='ramp' else 42 if kind=='flat' else i//w) & 255 for i in range(s))
    U=bytes((i*7 if kind=='ramp' else 88 if kind=='flat' else i//(w//2)+25) & 255 for i in range(s//2))
    V=bytes((i*13 if kind=='ramp' else 111 if kind=='flat' else i//(w//2)+127) & 255 for i in range(s//2))
    raw=Y+U+V
    packed=bytearray()
    for i in range(s//2):packed.extend([U[i],Y[2*i],V[i],Y[2*i+1]])
    def cand(op,data):return run([a.candidate,'video-'+op,'avui','yuv422p',str(w),str(h)],data)
    ferrum=cand('encode',raw)
    enc=common+['-f','rawvideo','-pix_fmt','uyvy422','-s',f'{w}x{h}','-i','pipe:0','-frames:v','1','-strict','experimental','-c:v','avui']
    reference=run(enc+['-f','image2pipe','pipe:1'],packed)
    if ferrum!=reference or cand('decode',reference)!=raw:raise RuntimeError('packet mismatch')
    # MOV carries AVUI metadata needed by oracle decode. Replace the exact
    # packet in the reference-generated MOV with the actual candidate packet.
    with tempfile.TemporaryDirectory() as d:
      path=pathlib.Path(d)/'avui.mov'
      run(enc+['-f','mov',str(path)],packed)
      mov=path.read_bytes()
      if mov.count(reference)!=1:raise RuntimeError('reference packet not unique in MOV')
      path.write_bytes(mov.replace(reference,ferrum,1))
      decoded=run(common+['-i',str(path),'-frames:v','1','-pix_fmt','uyvy422','-f','rawvideo','pipe:1'])
      if decoded!=packed:raise RuntimeError('oracle candidate raster mismatch')
    cases.append({'size':[w,h],'pattern':kind,'bytes_per_direction':len(raw),'wire_identical':True,'raster_sha256':hashlib.sha256(raw).hexdigest()})
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'reference_version':version,'passed':len(cases),'cases':cases},indent=2))
