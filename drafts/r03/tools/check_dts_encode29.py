"""DTS Core encode, real FFmpeg9.1 independent decode; non-musical fixtures."""
import argparse,hashlib,json,math,random,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert hashlib.sha256(Path(v).read_bytes()).hexdigest()==h
def run(c,b):
 r=subprocess.run(c,input=b,capture_output=True)
 if r.returncode:raise RuntimeError((c,r.stderr.decode(errors='replace')))
 return r.stdout
def s32(x):return struct.unpack('<'+'i'*(len(x)//4),x)
def pcm(ch,mode,n):
 r=random.Random(23);v=[0]*ch;b=[]
 for i in range(n):
  for j in range(ch):
   if mode=='silence':x=0
   elif mode=='impulse':x=(2**28 if j==0 else -2**27) if i%1024==333+j*101 else 0
   else:
    v[j]=(v[j]*45 + r.randrange(-2**30,2**30)*3)//48 if 512<=i<n-512 else 0
    x=v[j]
   b.append(x)
 return struct.pack('<'+'i'*len(b),*b)
cases=[];rejected=[]
for ch in (1,2):
 for mode,n in [('silence',512),('silence',6144),('noise',6144),('impulse',6144)]:
  raw=pcm(ch,mode,n);cmd=[a.candidate,'dts-core-encode','48000',str(ch),'-512']
  coded=run(cmd,raw)
  assert len(coded)==n//512*1024 and all(coded[i:i+4]==b'\x7f\xfe\x80\x01' for i in range(0,len(coded),1024))
  streams=json.loads(run([a.ffprobe,'-v','error','-f','dts','-show_streams','-of','json','-'],coded))['streams'];s=streams[0]
  assert len(streams)==1 and s['codec_name']=='dts' and int(s['channels'])==ch and int(s['sample_rate'])==48000 and int(s['bit_rate'])==768000 and s['profile']=='DTS'
  ref=run([a.ffmpeg,'-v','error','-f','dts','-i','-','-acodec','pcm_s32le','-f','s32le','-'],coded)
  our=run([a.candidate,'dts-decode','48000',str(ch),'-512'],coded)
  assert len(ref)==len(raw)==len(our)
  x,y,z=s32(raw),s32(ref),s32(our)
  snr=[]
  for j in range(ch):
   xx,yy=x[j::ch],y[j::ch]
   sig=sum(i*i for i in xx);err=sum((i-k)**2 for i,k in zip(xx,yy))
   if mode=='silence':assert sig==0 and err==0
   else:
    assert sig>0 and err>0
    db=10*math.log10(sig/err);assert db>= (40 if mode=='noise' else 30),(ch,mode,db);snr.append(db)
  peak=max(abs(i-k) for i,k in zip(y,z))
  rel=math.sqrt(sum((i-k)**2 for i,k in zip(y,z))/sum(i*i for i in y)) if any(y) else 0
  assert peak<=8192 and rel<=0.0001,(ch,mode,peak,rel)
  cases.append(dict(channels=ch,mode=mode,samples=n,coded_bytes=len(coded),snr_db=snr,native_max_abs_s32=peak,native_relative_rms=rel,coded_sha256=hashlib.sha256(coded).hexdigest()))
for name,b,c in [('truncated',raw[:-1],cmd),('partial',raw[:-4],cmd),('empty',b'',cmd),('rate',raw,[a.candidate,'dts-core-encode','44100','2','0']),('channel',raw,[a.candidate,'dts-core-encode','48000','3','0']),('clock-overflow',raw,[a.candidate,'dts-core-encode','48000','2',str(2**63-2)])]:
 r=subprocess.run(c,input=b,capture_output=True);assert r.returncode and not r.stdout;rejected.append(name)
print(json.dumps(dict(cases=cases,rejected=rejected,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha)))
