"""VVC metadata AUD pass/insert/remove on native fixed Wave29 IDR pictures."""
import argparse,hashlib,json,random,subprocess,struct
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,data=b''):return subprocess.check_output(cmd,input=data,stderr=subprocess.PIPE,timeout=60)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
def oracle(mode,b):
 return run([a.ffmpeg,'-v','error','-f','vvc','-i','pipe:0','-c','copy','-bsf:v','vvc_metadata=aud='+mode,'-f','vvc','pipe:1'],b)
def pixels(b):
 return run([a.ffmpeg,'-v','error','-f','vvc','-i','pipe:0','-pix_fmt','yuv420p10le','-f','rawvideo','pipe:1'],b)
units=[];cases=[];rejected=[]
for k in ('flat','ramp','noise'):
 rng=random.Random(42);samples=[513 if k=='flat' else 64+(i*13+i//64*7)%876 if k=='ramp' else rng.randrange(64,941) for i in range(6144)]
 raw=struct.pack('<%dH'%len(samples),*samples)
 original=run([a.candidate,'video-encode','vvc','yuv420p10le','64','64'],raw)
 bare=oracle('remove',original);aud=oracle('insert',original)
 units.append(original)
 baseline=pixels(original);assert len(baseline)==12288
 for how,b in [('native',original),('normalized',bare),('with-aud',aud)]:
  for mode in ('pass','insert','remove'):
   expected=oracle(mode,b);actual=run([a.candidate,'vvc-aud53',mode],b)
   assert actual==expected and pixels(actual)==baseline,(k,how,mode,len(actual),len(expected))
   meta=json.loads(run([a.ffprobe,'-v','error','-f','vvc','-show_packets','-show_data_hash','SHA256','-of','json','pipe:0'],actual))['packets']
   assert len(meta)==1 and int(meta[0]['size'])==len(actual) and meta[0]['data_hash'].lower()=='sha256:'+sha(actual) and 'K' in meta[0]['flags']
   cases.append([k,how,mode,len(actual),sha(actual)])
for b in units:
 for label,v in [('empty',b''),('partial',b[:15]),('duplicate',b+b),('dup_aud',bytes.fromhex('0000000100a188')*2+b),('bad_aud',bytes.fromhex('0000000100a118')+b),('wrong_config',b[:9]+bytes([b[9]^4])+b[10:]),('truncated_slice',b[:67]),('trailing_zero',b+b'\0'),('extra_nal',b+b'\0\0\1\0\xa1\x88'),('cap',b+b'\xff'*16384)]:
  for mode in ('pass','insert','remove'):
   r=subprocess.run([a.candidate,'vvc-aud53',mode],input=v,capture_output=True,timeout=15);assert r.returncode and not r.stdout,(label,mode)
   rejected.append([label,mode])
print(json.dumps(dict(profile='vvc_metadata AUD fixed Wave29 64x64 I-only IDR framing, normalized PH and VCL start codes, no generic entropy validation',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=rejected)))
