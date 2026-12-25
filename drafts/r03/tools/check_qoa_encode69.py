#!/usr/bin/env python3
"""Independent native-only QOA encoder: packet identity, FFmpeg crossdecode, quality."""
import argparse,random,json,subprocess,struct,math
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def source(n,ch,pat,rate):
 rng=random.Random(96817+n+ch+rate)
 v=[]
 for i in range(n):
  for c in range(ch):
   if pat=='dc':s=12345*(-1 if c else 1)
   elif pat=='silence':s=0
   elif pat=='ramp':s=(i*(71+13*c))%18000-9000
   elif pat=='pulse':s=(12000 if (i+c*19)%120<60 else -12000)
   elif pat=='noise':s=rng.randint(-8000,8000)
   elif pat=='smooth':s=int(14000*math.sin(0.13*i+c*0.6)+4000*math.sin(0.031*i-c))
   elif pat=='extrema':s=32767 if i%60<30 else -32768
   else:raise ValueError(pat)
   v.append(s)
 return struct.pack('<'+'h'*len(v),*v)
def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 for ch in [1,2]:
  for rate in [16000,22050,44100,48000]:
   for n,pat in [(1,'dc'),(19,'noise'),(20,'silence'),(21,'smooth'),(723,'ramp'),(1503,'pulse'),(5120,'smooth'),(5120,'noise'),(5120,'extrema')]:
    raw=source(n,ch,pat,rate)
    pkt=run([fm,'qoa-encode69',rate,ch,-17],raw)
    need(pkt==run([fm,'qoa-encode69',rate,ch,0],raw),'nondeterministic payload')
    need(pkt[:4]==bytes([ch])+rate.to_bytes(3,'big') and pkt[4:8]==struct.pack('>HH',n,len(pkt)) and len(pkt)==8+16*ch+8*((n+19)//20)*ch,'invalid native packet header/extent')
    f=b'qoaf'+struct.pack('>I',n)+pkt
    j=json.loads(run([fp,'-v','error','-f','qoa','-show_packets','-show_data','-of','json','pipe:0'],f))
    need(len(j['packets'])==1 and hexdump(j['packets'][0]['data'])==pkt,'reference packet identity')
    ref=run([ff,'-v','error','-f','qoa','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],f)
    dec=run([fm,'qoa-decode68',rate,ch,-17],pkt)
    need(dec==ref and len(ref)==len(raw),f'QOA native/foreign decode mismatch {rate=} {ch=} {n=} {pat=}')
    src=struct.unpack('<'+'h'*(n*ch),raw);out=struct.unpack('<'+'h'*(n*ch),ref)
    rms=(sum((x-y)**2 for x,y in zip(src,out))/(n*ch))**0.5
    sig=(sum(x*x for x in src)/(n*ch))**0.5
    snr=20*math.log10(max(sig,1)/max(rms,1e-10)) if sig else None
    limit={'dc':1.5,'silence':1.0,'smooth':1000,'noise':3000,'pulse':4500,'ramp':3000,'extrema':12000}[pat]
    need(rms<=limit,f'QOA quality {pat} {n} {ch} {rate}: rms={rms} snr={snr}')
    cases.append(dict(rate=rate,channels=ch,pattern=pat,samples=n,wire_bytes=len(pkt),rms=rms,snr_db=snr,rms_limit=limit,source_sha=sha(raw),wire_sha=sha(pkt),pcm_sha=sha(ref)))
 for label,rate,ch,pts,wire in [('empty',44100,2,0,b''),('partial',44100,2,0,b'abc'),('oversize-mono',44100,1,0,bytes(10242)),('oversize-stereo',44100,2,0,bytes(20484)),('channels',44100,3,0,bytes(6)),('rate',32000,2,0,bytes(4)),('clock-overflow',44100,2,2**63-1,bytes(4))]:
  q=subprocess.run([fm,'qoa-encode69',str(rate),str(ch),str(pts)],input=wire,capture_output=True,timeout=60)
  need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='Native QOA packet encoder mono/stereo; no upstream encoder parity, no mux. Authored signal quality and exact FFmpeg-decoded PCM cross-check.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
