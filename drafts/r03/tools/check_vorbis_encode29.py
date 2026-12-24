"""Whole-stream bounded raw Vorbis packet SPI; Ogg solely as reference transport."""
import argparse, hashlib, json, math, struct, subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert hashlib.sha256(Path(v).read_bytes()).hexdigest()==h
def run(cmd,data):return subprocess.check_output(cmd,input=data)
def f32(x):return struct.unpack('<'+'f'*(len(x)//4),x)
cases=[];rejected=[]
for ch in (1,2):
 for mode,rate,n in [('silence',44100,1024),('impulse',44100,4096),('tone',48000,8192)]:
  def signal(i,c):
   if mode=='silence':return 0
   if mode=='tone':return .3*math.sin(2*math.pi*(321+90*c)*i/rate)
   return .3*(-1)**c if i%1024==171+99*c else 0
  raw=b''.join(struct.pack('<f',signal(i,c)) for i in range(n) for c in range(ch))
  cmd=[a.candidate,'vorbis-encode',str(rate),str(ch),'-513'];coded=run(cmd,raw)
  assert coded.startswith(b'OggS')
  info=json.loads(run([a.ffprobe,'-v','error','-show_streams','-of','json','-'],coded))['streams']
  assert len(info)==1 and info[0]['codec_name']=='vorbis' and int(info[0]['sample_rate'])==rate and info[0]['channels']==ch
  decoded=run([a.ffmpeg,'-v','error','-i','-','-acodec','pcm_f32le','-f','f32le','-'],coded)
  assert len(decoded)==len(raw),(ch,mode,len(decoded),len(raw))
  x,y=f32(raw),f32(decoded);assert all(math.isfinite(v) for v in y)
  snr=[]
  for c in range(ch):
   ref=x[c::ch];got=y[c::ch];energy=sum(v*v for v in ref);err=sum((v-w)**2 for v,w in zip(ref,got))
   if mode=='silence':assert max(abs(v) for v in got)<=1e-8;snr.append(None)
   else:
    assert energy and err
    z=10*math.log10(energy/err);assert z>= (25 if mode=='impulse' else 35),(ch,mode,z)
    gain=sum(v*w for v,w in zip(ref,got))/energy;assert 0.97<=gain<=1.03,(ch,mode,gain)
    snr.append(z)
  cases.append({'channels':ch,'mode':mode,'rate':rate,'samples':n,'snr_db':snr,'coded_bytes':len(coded),'coded_sha256':hashlib.sha256(coded).hexdigest(),'decoded_sha256':hashlib.sha256(decoded).hexdigest()})
for name,broken,command in [('truncated',raw[:-1],cmd),('unaligned',raw[:-8],cmd),('minimum',raw[:256*8],cmd),('maximum',raw+b'\0'*256*8,cmd),('nan',struct.pack('<f',math.nan)+raw[4:],cmd),('range',struct.pack('<f',1.25)+raw[4:],cmd),('rate',raw,[a.candidate,'vorbis-encode','22050','2','0']),('channels',raw,[a.candidate,'vorbis-encode','48000','3','0']),('clock-overflow',raw,[a.candidate,'vorbis-encode','48000','2',str(2**63-2)])]:
 r=subprocess.run(command,input=broken,capture_output=True);assert r.returncode and not r.stdout;rejected.append(name)
print(json.dumps(dict(cases=cases,rejected=rejected,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha)))
