#!/usr/bin/env python3
"""DTS 48kHz 5.0(side), 1536kbit/s raw BE: native D/E and pinned oracle."""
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
def pcm(ch,mode,n):
 r=random.Random(23);v=[0]*ch;b=[]
 for i in range(n):
  for j in range(ch):
   if mode=='silence':x=0
   elif mode=='impulse':x=((-1)**j*(2**28-j*2**24)) if i%1024==333+j*101 else 0
   else:
    v[j]=(v[j]*45 + r.randrange(-2**30,2**30)*3)//48 if 512<=i<n-512 else 0
    x=v[j]
   b.append(x)
 return struct.pack('<'+'i'*len(b),*b)
cases=[];rejected=[]
rate=48000;ch=5;size=2048
for mode,n in [('silence',512),('silence',6144),('noise',6144),('impulse',6144)]:
 raw=pcm(ch,mode,n)
 foreign=run([a.ffmpeg,'-v','error','-f','s32le','-ar',str(rate),'-ac',str(ch),'-channel_layout','5.0(side)','-i','-','-strict','-2','-c:a','dca','-b:a','1536k','-f','dts','-'],raw)
 assert len(foreign)==n//512*size
 streams=json.loads(run([a.ffprobe,'-v','error','-f','dts','-show_streams','-of','json','-'],foreign))['streams'];s=streams[0]
 assert len(streams)==1 and s['codec_name']=='dts' and int(s['channels'])==ch and int(s['sample_rate'])==rate and int(s['bit_rate'])==1536000 and s['channel_layout']=='5.0(side)' and s['profile']=='DTS'
 ref=run([a.ffmpeg,'-v','error','-f','dts','-i','-','-acodec','pcm_s32le','-f','s32le','-'],foreign)
 dec=[a.candidate,'dts-decode',str(rate),str(ch),'-512'];our=run(dec,foreign);assert len(ref)==len(our)==len(raw)
 y,z=s32(ref),s32(our);peak=max(abs(i-k) for i,k in zip(y,z))
 rel=math.sqrt(sum((i-k)**2 for i,k in zip(y,z))/sum(i*i for i in y)) if any(y) else 0
 assert peak<=8192 and rel<=0.0001,(rate,ch,mode,peak,rel)
 cases.append(dict(rate=rate,channels=ch,mode=mode,samples=n,native_max_abs_s32=peak,native_relative_rms=rel))
 if mode=='noise':
  for name,b,c in [('truncated',foreign[:-1],dec),('magic',b'\0'+foreign[1:],dec),('wrong_clock',foreign,[a.candidate,'dts-decode','32000',str(ch),'0']),('wrong_channel',foreign,[a.candidate,'dts-decode',str(rate),'4','0']),('clock-overflow',foreign,[a.candidate,'dts-decode',str(rate),str(ch),str(2**63-2)]),('unqualified-encode',raw,[a.candidate,'dts-core-encode',str(rate),str(ch),'0'])]:
   r=subprocess.run(c,input=b,capture_output=True,timeout=60);assert r.returncode and not r.stdout;rejected.append([rate,ch,name])
print(json.dumps(dict(profile='DTS 48kHz 5.0(side) D 1536kbit/s raw BE foreign',cases=cases,rejected=rejected,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha)))
