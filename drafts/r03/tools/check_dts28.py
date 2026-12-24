"""DTS Core decode differential: absolute, unrenormalized, no alignment shift."""
import argparse, array, hashlib, json, math, struct, subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert hashlib.sha256(Path(v).read_bytes()).hexdigest()==h
def run(cmd,data):return subprocess.check_output(cmd,input=data)
def s32(x):return struct.unpack('<'+'i'*(len(x)//4),x)
cases=[];rejected=[]
for ch in (1,2):
 for mode in ('silence','tone','impulse'):
  def signal(i,c):
   if mode=='silence':return 0
   if mode=='tone':return int(3000*math.sin(2*math.pi*(321+90*c)*i/48000))
   return 5000*(1 if c==0 else -1) if i%1024==173+c*119 else 0
  n=8192
  raw=b''.join(struct.pack('<h',signal(i,c)) for i in range(n) for c in range(ch))
  coded=run([a.ffmpeg,'-v','error','-f','s16le','-ar','48000','-ac',str(ch),'-i','-','-strict','-2','-c:a','dca','-b:a','768k','-f','dts','-'],raw)
  assert len(coded)==n//512*1024
  expected=run([a.ffmpeg,'-v','error','-f','dts','-i','-','-f','s32le','-acodec','pcm_s32le','-'],coded)
  cmd=[a.candidate,'dts-decode','48000',str(ch),'-512'];actual=run(cmd,coded)
  assert len(actual)==len(expected)==n*ch*4
  x,y=s32(actual),s32(expected)
  peak=max(abs(i-j) for i,j in zip(x,y));den=sum(j*j for j in y)
  rel=math.sqrt(sum((i-j)**2 for i,j in zip(x,y))/den) if den else 0
  # Quantization tolerance: 8192 S32 units (< 0.000004 full scale); 0.01% normalized RMS.
  assert peak<=8192 and rel<=0.0001,(ch,mode,peak,rel)
  if mode!='silence':assert den>0 and any(x)
  else:assert peak==0
  cases.append({'channels':ch,'mode':mode,'samples':n,'max_abs_s32':peak,'relative_rms':rel,'coded_sha256':hashlib.sha256(coded).hexdigest(),'pcm_sha256':hashlib.sha256(actual).hexdigest()})
for reason,broken,command in [('truncated',coded[:-1],cmd),('magic',b'\0'+coded[1:],cmd),('channel',coded,[a.candidate,'dts-decode','48000','1','-512']),('rate',coded,[a.candidate,'dts-decode','44100','2','-512']),('clock-overflow',coded,[a.candidate,'dts-decode','48000','2',str(2**63-2)])]:
 r=subprocess.run(command,input=broken,capture_output=True);assert r.returncode and not r.stdout;rejected.append(reason)
print(json.dumps(dict(cases=cases,rejected=rejected,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha)))
