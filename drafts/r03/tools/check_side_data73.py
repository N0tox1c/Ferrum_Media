"""AAC edit-list induced skip-samples removal against pinned FFmpeg 9.1."""
import argparse,hashlib,json,struct,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(cmd,input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
cases=[];reject=[]
with tempfile.TemporaryDirectory() as td:
 path=Path(td)/'sample.m4a'
 for rate in (32000,44100,48000):
  for channels in (1,2):
   for src in (f'anoisesrc=r={rate}:d=0.1:seed=73',f'sine=r={rate}:frequency=999:d=0.15'):
    run([a.ffmpeg,'-v','error','-f','lavfi','-i',src,'-ac',str(channels),'-c:a','aac','-y',str(path)])
    m=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_entries','packet=size,pts,dts,duration,data_hash:packet_side_data','-show_data_hash','SHA256','-of','json',str(path)]))
    cmd=[a.ffmpeg,'-v','error','-i',str(path),'-map','0:a','-c','copy'];raw=run(cmd+['-f','data','pipe:1'])
    baseline=run(cmd+['-f','framecrc','pipe:1']).decode().splitlines();filtered=run(cmd+['-bsf:a','side_data=remove=skip_samples','-f','framecrc','pipe:1']).decode().splitlines()
    base=[v for v in baseline if not v.startswith('#')];ref=[v for v in filtered if not v.startswith('#')];assert len(base)==len(ref)==len(m['packets'])
    assert any('Skip Samples' in v for v in base) and all('Skip Samples' not in v for v in ref)
    inp=b'';exp=b'';pos=0;removed=0
    for i,q in enumerate(m['packets']):
     n=int(q['size']);v=raw[pos:pos+n];assert sha(v)==q['data_hash'].split(':')[1];pos+=n
     h=struct.pack('<Iqqq',n,q['pts'],q['dts'],q['duration']);side=q.get('side_data_list',[]);assert len(side)<=1
     if side:
      s=side[0];assert s['side_data_type']=='Skip Samples' and 'Skip Samples' in base[i]
      b=struct.pack('<IIBB',s['skip_samples'],s['discard_padding'],s['skip_reason'],s['discard_reason']);inp+=h+b'\1'+b+v;removed+=1
     else:inp+=h+b'\0'+v
     exp+=h+b'\0'+v
     assert base[i].split(', S=')[0]==ref[i]
    got=run([a.candidate,'skip-samples73'],inp);assert got==exp and pos==len(raw) and removed>0
    cases.append([rate,channels,src,len(base),removed,sha(got)])
for label,b in [('empty',b''),('truncated',inp[:-1]),('bad-side-count',inp[:28]+b'\2'+inp[29:]),('bad-duration',inp[:20]+struct.pack('<q',-1)+inp[28:]),('tail',inp+b'x')]:
 r=subprocess.run([a.candidate,'skip-samples73'],input=b,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append(label)
print(json.dumps(dict(profile='side_data remove=skip_samples only, AAC packets with MP4 edit-list induced gapless trim; preserve exact raw payload and timing and unrelated annotations',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
