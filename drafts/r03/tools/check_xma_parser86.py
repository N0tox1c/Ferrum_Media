"""XMA2 packet envelope: synthetic header-marked opaque data in authored
WAVEFORMATEX, exact packet hashes/durations vs pinned FFprobe. No entropy."""
import argparse,hashlib,json,random,struct,subprocess
from fractions import Fraction
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):
 q=subprocess.run(cmd,input=b,capture_output=True,timeout=60)
 assert q.returncode==0,(cmd,q.stderr[-3000:])
 return q.stdout
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
cases=[];reject=[]
def wave(rate,ch,raw,counts):
 # XMA2 WAVEFORMATEX with one stream, rate and channel mask, exact
 # authored block/packet extents and total claimed sample count.
 n=sum(counts)*512
 fmt=struct.pack('<HHIIHHH',0x166,ch,rate,16000,2048,16,34)+struct.pack('<HIIIIIIIBBH',1,4 if ch==1 else 3,n,2048,0,n,0,0,0,4,len(counts))
 body=b'WAVEfmt '+struct.pack('<I',len(fmt))+fmt+b'data'+struct.pack('<I',len(raw))+raw
 return b'RIFF'+struct.pack('<I',len(body))+body
def compare(rate,ch,counts,pattern):
 r=random.Random(13790+rate+ch+len(counts))
 wire=b''.join(bytes([count<<2,0,0,0])+(bytes(2044) if pattern=='zero' else r.randbytes(2044)) for count in counts)
 wav=wave(rate,ch,wire,counts)
 j=json.loads(run([a.ffprobe,'-v','error','-f','wav','-max_size','2048','-show_packets','-show_streams','-show_entries','packet=size,pts,dts,duration,pos,flags,data_hash:stream=codec_name,time_base,sample_rate,channels','-show_data_hash','SHA256','-of','json','pipe:0'],wav))
 s=j['streams'][0];assert (s['codec_name'],int(s['sample_rate']),s['channels'])==('xma2',rate,ch)
 clock=Fraction(s['time_base'])*rate;assert len(j['packets'])==len(counts)
 pos=0;pts=0;base=int(j['packets'][0]['pos']);want=b''
 for ref,count in zip(j['packets'],counts):
  n=int(ref['size']);v=wire[pos:pos+n]
  assert n==2048 and int(ref['pos'])==pos+base and ref['flags']=='K__' and ref['data_hash']=='SHA256:'+sha(v),(rate,ch,ref)
  dur=count*512;assert (Fraction(ref['pts'])*clock,Fraction(ref['dts'])*clock,Fraction(ref['duration'])*clock)==(pts,pts,dur),(rate,ch,ref)
  want+=struct.pack('<IqqQ',n,pts,dur,pos)+v;pos+=n;pts+=dur
 assert pos==len(wire)
 for c in (1,3,7,2047,2048,2049,4096,65536):
  got=run([a.candidate,'xma-parse86',str(rate),str(ch),str(c)],wire)
  assert got==want,(rate,ch,counts,pattern,c)
  cases.append([rate,ch,counts,pattern,c,len(counts),sha(got)])
 return wire
for rate in (32000,44100,48000):
 for ch in (1,2):
  for counts in ([1],[1,2,3,4,5],[1,7,16,31,63,2]):
   for pattern in ('zero','opaque-noise'):wire=compare(rate,ch,counts,pattern)
b=wire[:2048];mut=lambda b,i,v:b[:i]+bytes([v])+b[i+1:]
for label,w,rate,ch in [
 ('empty',b'',48000,1),('partial',b[:-1],48000,1),('late-partial',b+b[:-1],48000,1),('trailing',b+b'x',48000,1),
 ('zero-frames',mut(b,0,0),48000,1),('first-offset-hi',mut(b,0,b[0]|1),48000,1),('first-offset-mid',mut(b,1,1),48000,1),
 ('first-offset-low',mut(b,2,8),48000,1),('packet-metadata',mut(b,2,1),48000,1),('skip-packets',mut(b,3,1),48000,1),
 ('late-skip',b+mut(b,3,1),48000,1),('wrong-rate',b,16000,1),('wrong-channels',b,48000,6)]:
 for c in (1,7,65536):
  q=subprocess.run([a.candidate,'xma-parse86',str(rate),str(ch),str(c)],input=w,capture_output=True,timeout=15)
  assert q.returncode and not q.stdout,(label,c)
  reject.append([label,c])
print(json.dumps(dict(profile='Single stream XMA2 2048-byte packet envelope, 6-bit positive frame counts and 512 samples/frame, 32/44.1/48kHz mono/stereo, zero first-frame offset/metadata/skip byte. Authored WAVEFORMATEX + opaque synthetic payload. No continuation/interleaving/XMA1/entropy claim.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
