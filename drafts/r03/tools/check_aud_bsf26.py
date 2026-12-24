"""Cross-check H264/HEVC metadata AUD-only single-IDR Annex B profiles."""
import argparse,hashlib,json,pathlib,subprocess
p=argparse.ArgumentParser()
for k in ('candidate','ffmpeg','candidate-sha','ffmpeg-sha','fixture-generator','fixture-generator-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(p):return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()
pin='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651';gpin='51ed6e2755d9e0a99607670e0783784be02bde417c933e7fc41ec5693b450983'
if sha(a.ffmpeg)!=pin or a.ffmpeg_sha!=pin or sha(a.candidate)!=a.candidate_sha or sha(a.fixture_generator)!=gpin or a.fixture_generator_sha!=gpin:raise SystemExit('binary hash mismatch')
def run(argv,b=b''):
    r=subprocess.run(argv,input=b,capture_output=True,timeout=60)
    if r.returncode:raise RuntimeError(r.stderr.decode(errors='replace'))
    return r.stdout
common=[a.ffmpeg,'-nostdin','-v','error'];version=run([a.ffmpeg,'-version']).decode().splitlines()[0]
if not version.startswith('ffmpeg version 9.1 '):raise RuntimeError(version)
cases=[]
for codec,enc,opts,head in [
 ('h264','libx264',['-x264-params','aud=0:repeat-headers=1:slices=1'],b'\0\0\0\1\x09\x10'),
 ('hevc','libx265',['-x265-params','aud=0:repeat-headers=1:slices=1:pools=1:frame-threads=1:log-level=error'],b'\0\0\0\1\x46\x01\x10')]:
 for w,h,crf in [(64,64,22),(96,64,30),(128,96,26)]:
    frame=run([a.fixture_generator,'-nostdin','-v','error','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate=25','-frames:v','1','-c:v',enc,'-pix_fmt','yuv420p','-crf',str(crf),'-threads','1']+opts+['-f',codec,'pipe:1'])
    if frame.startswith(head):raise RuntimeError('fixture already contains AUD')
    for present in (False,True):
      raw=head+frame if present else frame
      for mode in ('pass','insert','remove'):
        if codec=='h264' and present and mode=='insert':
            rejected=subprocess.run([a.candidate,'aud-bsf',codec,mode],input=raw,capture_output=True,timeout=30)
            if rejected.returncode==0 or rejected.stdout:raise RuntimeError('H264 existing-AUD insert accepted')
            continue
        cand=run([a.candidate,'aud-bsf',codec,mode],raw)
        ref=run(common+['-f',codec,'-i','pipe:0','-map','0:v:0','-c','copy','-bsf:v',codec+'_metadata=aud='+mode,'-f',codec,'pipe:1'],raw)
        expected=raw if mode=='pass' else head+frame if mode=='insert' else frame
        if cand!=ref or cand!=expected:raise RuntimeError(f'{codec} {w} {h} {mode} AUD packet mismatch')
        cases.append({'codec':codec,'size':[w,h],'crf':crf,'input_has_aud':present,'mode':mode,'output_bytes':len(cand),'sha256':hashlib.sha256(cand).hexdigest()})
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'fixture_generator_sha256':gpin,'reference_version':version,'passed':len(cases),'cases':cases},indent=2))
