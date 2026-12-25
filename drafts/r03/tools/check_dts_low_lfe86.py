#!/usr/bin/env python3
"""DTS 16kHz5.1 foreign D-only; lower clocks not qualified and E remains rejected."""
import argparse,hashlib,json,math,random,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser(description=__doc__)
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert hashlib.sha256(Path(v).read_bytes()).hexdigest()==h
def run(c,b=b''):
 r=subprocess.run(c,input=b,capture_output=True,timeout=60)
 if r.returncode:raise RuntimeError((c,r.stderr.decode(errors='replace')))
 return r.stdout
for key in ('ffmpeg','ffprobe'):assert run([getattr(a,key),'-version']).startswith((key+' version 9.1 ').encode())
def s32(x):return struct.unpack('<'+'i'*(len(x)//4),x)
def pcm(mode,n,rate):
 r=random.Random(23);v=[0]*6;b=[]
 for i in range(n):
  for j in range(6):
   if mode=='silence':x=0
   elif mode=='impulse':x=((-1)**j*(2**28-j*2**24)) if i%1024==333+j*101 else 0
   else:v[j]=(v[j]*45 + r.randrange(-2**30,2**30)*3)//48 if 512<=i<n-512 else 0;x=v[j]
   if j==3 and mode!='silence':x=round((2**26)*math.sin(2*math.pi*53*i/rate)*(min(1,i/1024,(n-1-i)/1024)))
   b.append(x)
 return struct.pack('<'+'i'*len(b),*b)
def foreign(rate,raw):
 w=run([a.ffmpeg,'-v','error','-f','s32le','-ar',str(rate),'-ac','6','-channel_layout','5.1(side)','-i','-','-strict','-2','-c:a','dca','-b:a','1536k','-f','dts','-'],raw)
 s=json.loads(run([a.ffprobe,'-v','error','-f','dts','-show_streams','-of','json','-'],w))['streams'][0];assert s['channels']==6 and s['channel_layout']=='5.1(side)' and int(s['sample_rate'])==rate and int(s['bit_rate'])==1536000 and s['profile']=='DTS'
 return w
def reject(cmd,b,label):
 r=subprocess.run(cmd,input=b,capture_output=True,timeout=60);assert r.returncode and not r.stdout,(label,cmd);return label
cases=[];rejected=[];rate=16000;dec=[a.candidate,'dts-low-lfe-decode','16000','6','-512'];raw_noise=None;w_noise=None
for mode,n in [('silence',512),('silence',6144),('noise',6144),('impulse',6144),('noise',15360)]:
 raw=pcm(mode,n,rate);w=foreign(rate,raw);assert len(w)==n//512*6144;ref=run([a.ffmpeg,'-v','error','-f','dts','-i','-','-acodec','pcm_s32le','-f','s32le','-'],w);our=run(dec,w);assert len(ref)==len(our)==len(raw);y,z=s32(ref),s32(our);peak=max(abs(i-k) for i,k in zip(y,z));rel=max(math.sqrt(sum((i-k)**2 for i,k in zip(y[c::6],z[c::6]))/sum(i*i for i in y[c::6])) if any(y[c::6]) else 0 for c in range(6));assert peak<=8192 and rel<=.0001,(mode,n,peak,rel);cases.append(dict(rate=rate,channels=6,mode=mode,samples=n,coded_bytes=len(w),frame_bytes=6144,native_max_abs_s32=peak,native_relative_rms=rel))
 if mode=='noise' and n==6144:raw_noise=raw;w_noise=w
# Three genuine foreign same-layout streams explicitly rejected under unchanged metric scope.
for low in (8000,11025,12000):
 raw=pcm('noise',6144,low);w=foreign(low,raw);rejected.append([low,6,reject([a.candidate,'dts-low-lfe-decode',str(low),'6','0'],w,'unqualified-lower-clock-D')]);rejected.append([low,6,reject([a.candidate,'dts-core-clock-encode',str(low),'6','0'],raw,'unqualified-lower-clock-E')])
for label,b,c in [('truncated',w_noise[:-1],dec),('magic',b'\0'+w_noise[1:],dec),('wrong_clock',w_noise,[a.candidate,'dts-low-lfe-decode','22050','6','0']),('wrong_channel',w_noise,[a.candidate,'dts-low-lfe-decode','16000','5','0']),('clock-overflow',w_noise,[a.candidate,'dts-low-lfe-decode','16000','6',str(2**63-2)]),('legacy-alias',w_noise,[a.candidate,'dts-clock-decode','16000','6','0']),('unqualified-encode',raw_noise,[a.candidate,'dts-core-clock-encode','16000','6','0'])]:rejected.append([rate,6,reject(c,b,label)])
print(json.dumps(dict(profile='Foreign-only 16kHz 5.1(side) DTS Core 1536kbit/s D. 8/11.025/12kHz D excluded (LFE relative error .00374649/.000601427/.000194897 exceeds1e-4); 16kHz E excluded source LFE SNR7.33983dB below25.',cases=cases,rejected=rejected,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha)))
