"""Explicit SEI-only removal in single-IDR H.264/HEVC access units."""
import argparse,hashlib,json,pathlib,re,subprocess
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
for codec,enc,opts,types in [
 ('h264','libx264',['-x264-params','aud=0:repeat-headers=1:slices=1'],{6}),
 ('hevc','libx265',['-x265-params','aud=0:repeat-headers=1:slices=1:pools=1:frame-threads=1:log-level=error'],{39,40})]:
 for w,h in [(64,64),(96,64),(128,96)]:
    frame=run([a.fixture_generator,'-nostdin','-v','error','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate=25','-frames:v','1','-c:v',enc,'-pix_fmt','yuv420p','-crf','25','-threads','1']+opts+['-f',codec,'pipe:1'])
    m=list(re.finditer(b'\x00\x00(?:\x00)?\x01',frame))
    expected=b''.join(frame[x.start():(m[i+1].start() if i+1<len(m) else len(frame))] for i,x in enumerate(m) if (frame[x.end()]&31 if codec=='h264' else (frame[x.end()]>>1)&63) not in types)
    if len(expected)>=len(frame):raise RuntimeError('fixture missing SEI')
    for have_sei in (True,False):
      raw=frame if have_sei else expected
      cand=run([a.candidate,'filter-units',codec],raw)
      ref=run(common+['-f',codec,'-i','pipe:0','-map','0:v:0','-c','copy','-bsf:v','filter_units=remove_types='+'|'.join(map(str,sorted(types))),'-f',codec,'pipe:1'],raw)
      if cand!=ref or cand!=expected:raise RuntimeError(f'{codec} SEI removal mismatch')
      cases.append({'codec':codec,'size':[w,h],'input_has_sei':have_sei,'removed_bytes':len(raw)-len(cand),'output_bytes':len(cand),'sha256':hashlib.sha256(cand).hexdigest()})
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'fixture_generator_sha256':gpin,'reference_version':version,'passed':len(cases),'cases':cases},indent=2))
