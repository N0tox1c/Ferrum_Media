"""GSM raw elementary parser, independent libgsm synthetic input and FFprobe 9.1 reference."""
import argparse, hashlib, json, struct, subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):
 p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:
 assert sha(Path(v).read_bytes())==h
def run(argv,b=b''):return subprocess.check_output(argv,input=b)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
from check_gsm_encode33 import material,libwire,GOLD,LIBGSM_SHA
lib=Path('/lib/x86_64-linux-gnu/libgsm.so.1')
cases=[];reject=[]
for kind,n in [('silence',3),('impulses',29),('noise',31),('low',19),('edges',23)]:
 b=libwire(lib,material(kind,n));assert sha(b)==GOLD[kind][0]
 ref=json.loads(run([a.ffprobe,'-v','error','-f','gsm','-show_packets','-show_data_hash','sha256','-of','json','-'],b))['packets']
 assert len(ref)==n
 want=b''
 for i,p in enumerate(ref):
  frame=b[i*33:i*33+33];assert int(p['size'])==33 and int(p['pos'])==i*33 and int(p['pts'])==int(p['dts'])==i and int(p['duration'])==1 and p['data_hash'].split(':')[1]==sha(frame)
  want+=struct.pack('<I',33)+frame
 for c in [1,2,7,33,34,4096,65536]:
  assert run([a.candidate,'gsm-parse34',str(c)],b)==want
  cases.append([kind,n,c,len(b),sha(want)])
for k,raw in {'empty':b'','truncated':b[:-1],'wrong-initial-magic':b'\0'+b[1:],'wrong-later-magic':b[:33]+b'\0'+b[34:],'junk-tail':b+b'\0','WAV':b'RIFF'+b}.items():
 r=subprocess.run([a.candidate,'gsm-parse34','7'],input=raw,capture_output=True);assert r.returncode and not r.stdout,k
 reject.append(k)
print(json.dumps(dict(profile='aligned GSM FR 8kHz mono raw framing, 160 sample clock',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,independent_libgsm_sha=LIBGSM_SHA,cases=cases,reject=reject)))
