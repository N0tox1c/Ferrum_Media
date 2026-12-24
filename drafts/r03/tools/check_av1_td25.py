"""One self-contained low-overhead AV1 OBU temporal unit: compare TD actions."""
import argparse,hashlib,json,pathlib,subprocess,struct
p=argparse.ArgumentParser()
for k in ('candidate','ffmpeg','candidate-sha','ffmpeg-sha','fixture-generator','fixture-generator-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(p):return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()
pin='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651';gpin='51ed6e2755d9e0a99607670e0783784be02bde417c933e7fc41ec5693b450983'
if sha(a.ffmpeg)!=pin or a.ffmpeg_sha!=pin or sha(a.candidate)!=a.candidate_sha or sha(a.fixture_generator)!=gpin or a.fixture_generator_sha!=gpin:raise SystemExit('binary hash mismatch')
def run(argv,b=b''):
    r=subprocess.run(argv,input=b,capture_output=True,timeout=30)
    if r.returncode:raise RuntimeError(r.stderr.decode(errors='replace'))
    return r.stdout
common=[a.ffmpeg,'-nostdin','-v','error']
version=run([a.ffmpeg,'-version']).decode().splitlines()[0]
if not version.startswith('ffmpeg version 9.1 '):raise RuntimeError(version)
cases=[]
for w,h,crf in [(16,16,20),(32,32,28),(64,48,35),(128,96,24)]:
    frame=run([a.fixture_generator,'-nostdin','-v','error','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate=25','-frames:v','1','-c:v','libaom-av1','-cpu-used','8','-still-picture','1','-crf',str(crf),'-threads','1','-pix_fmt','yuv420p','-f','obu','pipe:1'])
    if not frame.startswith(b'\x12\0'):raise RuntimeError('fixture missing delimiter')
    for present in (False,True):
        raw=frame if present else frame[2:]
        ivf=struct.pack('<4sHH4sHHIIII',b'DKIF',0,32,b'AV01',w,h,25,1,1,0)+struct.pack('<IQ',len(raw),0)+raw
        for mode in ('pass','insert','remove'):
            candidate=run([a.candidate,'av1-td',mode],raw)
            hashes=run(common+['-f','ivf','-i','pipe:0','-map','0:v:0','-c','copy','-bsf:v','av1_metadata=td='+mode,'-f','framehash','-hash','sha256','pipe:1'],ivf).decode().splitlines()
            expected=[(int(l.split(',')[-2].strip()),l.split(',')[-1].strip()) for l in hashes if l and not l.startswith('#')]
            got=(len(candidate),hashlib.sha256(candidate).hexdigest())
            if [got]!=expected:raise RuntimeError('AV1 TD oracle mismatch')
            shape=raw if mode=='pass' else frame if mode=='insert' else frame[2:]
            if candidate!=shape:raise RuntimeError('non-TD OBU bytes changed')
            cases.append({'size':[w,h],'crf':crf,'input_has_td':present,'mode':mode,'output_bytes':got[0],'sha256':got[1]})
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'fixture_generator_sha256':gpin,'reference_version':version,'passed':len(cases),'cases':cases},indent=2))
