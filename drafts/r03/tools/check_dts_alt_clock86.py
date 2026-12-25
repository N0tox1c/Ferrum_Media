#!/usr/bin/env python3
"""DTS alternate 2.1/3.1/4.1-side at 22.05/44.1 kHz, 1536kbit/s raw BE: native D/E and pinned oracle."""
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
def pcm(ch,mode,n,rate):
 r=random.Random(23);v=[0]*ch;b=[]
 for i in range(n):
  for j in range(ch):
   if mode=='silence':x=0
   elif mode=='impulse':x=((-1)**j*(2**28-j*2**24)) if i%1024==333+j*101 else 0
   else:
    v[j]=(v[j]*45 + r.randrange(-2**30,2**30)*3)//48 if 512<=i<n-512 else 0
    x=v[j]
   if j=={3:2,4:3,5:2}[ch] and mode!="silence":x=round((2**26)*math.sin(2*math.pi*53*i/rate)*(min(1,i/1024,(n-1-i)/1024)))
   b.append(x)
 return struct.pack('<'+'i'*len(b),*b)
cases=[];rejected=[]
for rate in (22050,44100):
 for ch in (3,4,5):
  for mode,n in [('silence',512),('silence',6144),('noise',6144),('impulse',6144),('noise',15360)]:
   raw=pcm(ch,mode,n,rate);alias='dts-core-alt-clock-encode';cmd=[a.candidate,alias,str(rate),str(ch),'-512']
   coded=run(cmd,raw);size=(2*48000*1024//rate)&~1
   assert len(coded)==n//512*size and all(coded[i:i+4]==b'\x7f\xfe\x80\x01' for i in range(0,len(coded),size))
   streams=json.loads(run([a.ffprobe,'-v','error','-f','dts','-show_streams','-of','json','-'],coded))['streams'];s=streams[0]
   assert len(streams)==1 and s['codec_name']=='dts' and int(s['channels'])==ch and int(s['sample_rate'])==rate and int(s['bit_rate'])==1536000 and s['channel_layout']=={3:'2.1',4:'3.1',5:'5 channels (FL+FR+LFE+SL+SR)'}[ch] and s['profile']=='DTS'
   ref=run([a.ffmpeg,'-v','error','-f','dts','-i','-','-acodec','pcm_s32le','-f','s32le','-'],coded)
   dec=[a.candidate,'dts-alt-clock-decode',str(rate),str(ch),'-512'];our=run(dec,coded)
   assert len(ref)==len(raw)==len(our)
   x,y,z=s32(raw),s32(ref),s32(our);snr=[]
   for j in range(ch):
    xx,yy=x[j::ch],y[j::ch]
    sig=sum(i*i for i in xx);err=sum((i-k)**2 for i,k in zip(xx,yy))
    if mode=='silence':assert sig==0 and err==0
    else:
     assert sig>0 and err>0
     db=10*math.log10(sig/err);assert db>= (25 if j=={3:2,4:3,5:2}[ch] else 40 if mode=='noise' else 30),(rate,ch,mode,db);snr.append(db)
   peak=max(abs(i-k) for i,k in zip(y,z))
   rel=max(math.sqrt(sum((i-k)**2 for i,k in zip(y[c::ch],z[c::ch]))/sum(i*i for i in y[c::ch])) if any(y[c::ch]) else 0 for c in range(ch))
   assert peak<=8192 and rel<=0.0001,(rate,ch,mode,peak,rel)
   cases.append(dict(rate=rate,channels=ch,mode=mode,samples=n,coded_bytes=len(coded),snr_db=snr,native_max_abs_s32=peak,native_relative_rms=rel))
   if mode=='noise' and n==6144:
    foreign=run([a.ffmpeg,'-v','error','-f','s32le','-ar',str(rate),'-ac',str(ch),'-channel_layout',{3:'2.1',4:'3.1',5:'FL+FR+LFE+SL+SR'}[ch],'-i','-','-strict','-2','-c:a','dca','-b:a','1536k','-f','dts','-'],raw)
    # FFmpeg's experimental DCA encoder does not emit these alternate
    # LFE modes. Require exact observed layout conversion and reject it
    # under the named alternate decoder, rather than mislabeling a corpus.
    fs=json.loads(run([a.ffprobe,'-v','error','-f','dts','-show_streams','-of','json','-'],foreign))['streams'][0]
    assert fs['channel_layout']==('stereo' if ch==3 else '5.1(side)') and fs['channels']==(2 if ch==3 else 6)
    proc=subprocess.run(dec,input=foreign,capture_output=True,timeout=60);assert proc.returncode and not proc.stdout
    rejected.append([rate,ch,'foreign-layout-conversion'])
    # A ceiling-to-four frame width is qualified on the main indexed
    # profiles, not these alternate LFE wire profiles. Explicitly reject
    # an otherwise structurally valid widened native header and pad.
    refsize=((1536000*64+rate*4-1)//(rate*4))*4;wide=bytearray(coded[:size]);v=refsize-1
    for k in range(14):
     pos=46+k;wide[pos//8]=(wide[pos//8]&~(1<<(7-pos%8)))|(((v>>(13-k))&1)<<(7-pos%8))
    wide+=bytes(refsize-size);r=subprocess.run(dec,input=wide,capture_output=True,timeout=60);assert r.returncode and not r.stdout;rejected.append([rate,ch,'unqualified-ceiling-width'])
    for name,b,c in [('truncated',coded[:-1],dec),('magic',b'\0'+coded[1:],dec),('wrong_clock',coded,[a.candidate,'dts-alt-clock-decode',str(44100 if rate==22050 else 22050),str(ch),'0']),('partial',raw[:-4],cmd),('rate',raw,[a.candidate,alias,'24001',str(ch),'0']),('channel',raw,[a.candidate,alias,str(rate),'7','0']),('old-decode',coded,[a.candidate,'dts-decode',str(rate),str(ch),'0']),('old-alt-decode',coded,[a.candidate,'dts-alt-lfe-decode',str(rate),str(ch),'0']),('old-alt-encode',raw,[a.candidate,'dts-core-alt-lfe-encode',str(rate),str(ch),'0']),('clock-overflow',raw,[a.candidate,alias,str(rate),str(ch),str(2**63-2)])]:
     r=subprocess.run(c,input=b,capture_output=True,timeout=60);assert r.returncode and not r.stdout;rejected.append([rate,ch,name])
for rate,ch in ((44100,6),(24000,3),(22050,2),(16000,3)):
 raw=bytes(ch*512*4);r=subprocess.run([a.candidate,'dts-core-alt-clock-encode',str(rate),str(ch),'0'],input=raw,capture_output=True,timeout=60);assert r.returncode and not r.stdout;rejected.append([rate,ch,'unsupported-extension'])
print(json.dumps(dict(cases=cases,rejected=rejected,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha)))
