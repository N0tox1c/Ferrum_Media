"""E-AC-3 core independent+dependent syncframe structural profile vs pinned FFmpeg."""
import argparse,hashlib,json,subprocess,struct,tempfile,zlib
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,data=b''):return subprocess.check_output(cmd,input=data,stderr=subprocess.PIPE,timeout=60)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
cases=[];reject=[]
for hz in (32000,44100,48000):
 for ch in (1,2):
  pcm=b''.join(struct.pack('<h',((i*73+919)%6001)-3000) for i in range(1536*ch*5))
  raw=run([a.ffmpeg,'-v','error','-f','s16le','-ar',str(hz),'-ac',str(ch),'-i','pipe:0','-c:a','eac3','-b:a','192k','-f','eac3','pipe:1'],pcm)
  frames=[]
  while raw:
   assert raw[:2]==bytes((11,119));n=2*(1+((raw[2]&7)<<8)+raw[3]);assert 8<=n<=len(raw);frames.append(raw[:n]);raw=raw[n:]
  assert len(frames)>=4
  for dep in (False,True):
   # Synthetic dependent header for structural testing; no claim that its
   # body is decodable as an extension, no dependent audio oracle.
   packets=[b+(b[:2]+bytes((b[2]|64,))+b[3:] if dep else b'') for b in frames]
   ref=run([a.ffmpeg,'-v','error','-f','eac3','-i','pipe:0','-map','0:a','-c','copy','-bsf:a','eac3_core','-f','eac3','pipe:1'],frames[0]+b''.join(packets))
   assert ref.startswith(frames[0]);ref=ref[len(frames[0]):]
   result=b''.join(run([a.candidate,'eac3-core57'],q) for q in packets)
   assert ref==result==b''.join(frames),(hz,ch,dep,len(ref),len(result))
   cases.append([hz,ch,dep,len(frames),sha(ref)])
  b=frames[0];dep=b[:2]+bytes((b[2]|64,))+b[3:]
  for label,data in [('empty',b''),('truncated',b[:-1]),('bad-sync',b'x'+b[1:]),('trailing',b+b'x'),('extra-independent',b+b),('orphan-dependent',dep),('two-dependents',b+dep+dep),('truncated-dependent',b+dep[:-1]),('dependent-id',b+dep[:2]+bytes((dep[2]|8,))+dep[3:]),('bad-clock',b+dep[:4]+bytes((dep[4]^16,))+dep[5:]),('bad-bsid',b[:5]+bytes((0,))+b[6:]),('half-rate',b[:4]+bytes((b[4]|192,))+b[5:])]:
   ex=subprocess.run([a.candidate,'eac3-core57'],input=data,capture_output=True,timeout=10);assert ex.returncode and not ex.stdout,label;reject.append([hz,ch,label])
print(json.dumps(dict(profile='E-AC-3 bsid16 full-rate independent zero + optional same-clock dependent zero; structural only, no dependent audio/CRC validation',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
