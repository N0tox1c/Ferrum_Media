"""Canonical VVC IDRs generated from actual native Wave29 encoder."""
import argparse,hashlib,json,random,subprocess,struct
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,data):return subprocess.check_output(cmd,input=data,stderr=subprocess.PIPE,timeout=60)
units=[]
for k in ('flat','ramp','noise'):
 rng=random.Random(42);samples=[513 if k=='flat' else 64+(i*13+i//64*7)%876 if k=='ramp' else rng.randrange(64,941) for i in range(6144)]
 raw=struct.pack('<%dH'%len(samples),*samples)
 units.append(run([a.candidate,'video-encode','vvc','yuv420p10le','64','64'],raw))
blob=b''.join(units);meta=json.loads(run([a.ffprobe,'-v','error','-f','vvc','-show_packets','-show_data_hash','SHA256','-of','json','pipe:0'],blob))['packets'];assert len(meta)==len(units)
pos=0
for m,u in zip(meta,units):
 assert int(m['pos'])==pos and int(m['size'])==len(u) and m['data_hash'].lower()=='sha256:'+sha(u) and 'K' in m['flags'],(m,len(u));pos+=len(u)
expected=b''.join(struct.pack('<I',len(u))+u for u in units);cases=[]
for chunk in (1,2,3,7,17,64,127,4096,65536):
 assert run([a.candidate,'vvc-parse',str(chunk)],blob)==expected
 cases.append(dict(chunk=chunk,packets=len(units),bytes=len(blob),sha=sha(expected)))
rejected=[]
for chunk,b,why in [(0,blob,'zero_chunk'),(1,blob[:4],'partial'),(3,b'\0\0\1'+blob[4:],'three_byte_prefix'),(7,blob+b'\0\0\0\1\0','partial_next'),(17,blob[:8]+bytes([blob[8]^1])+blob[9:],'changed_config')]:
 r=subprocess.run([a.candidate,'vvc-parse',str(chunk)],input=b,capture_output=True,timeout=10);assert r.returncode and not r.stdout;rejected.append(why)
print(json.dumps(dict(passed=len(cases),cases=cases,rejected=rejected)))
