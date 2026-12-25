#!/usr/bin/env python3
"""Authored QOA frames; compare to the pinned FFmpeg 9.1 decoder."""
import argparse,random,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def frame(rate,ch,n,pat):
 r=random.Random(31823+rate+ch+n)
 states=[([0,0,0,0],[0,0,-8192,16384]) if pat in ('anchor','full') else ([r.randint(-150,150) for _ in range(4)],[r.randint(-1000,1000) for _ in range(4)]) if pat=='noise' else ([0]*4,[0]*4) for _ in range(ch)]
 data=b''.join(struct.pack('>8h',*(h+w)) for h,w in states)
 for group in range((n+19)//20):
  for c in range(ch):
   sf=(group+c)%16 if pat=='sweep' else r.randrange(4) if pat in ('noise','full') else c
   q=[(j+c+group)%8 if pat=='sweep' else r.randrange(8) if pat in ('noise','full') else 0 for j in range(20)]
   data+=(sf<<60|sum(v<<(57-3*j) for j,v in enumerate(q))).to_bytes(8,'big')
 return bytes([ch])+rate.to_bytes(3,'big')+struct.pack('>HH',n,len(data)+8)+data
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
   for n,pat in [(1,'anchor'),(19,'noise'),(20,'anchor'),(21,'noise'),(320,'sweep'),(727,'noise'),(5120,'full')]:
    pkt=frame(rate,ch,n,pat);f=b'qoaf'+struct.pack('>I',n)+pkt
    j=json.loads(run([fp,'-v','error','-f','qoa','-show_packets','-show_data','-of','json','pipe:0'],f))
    need(len(j['packets'])==1 and hexdump(j['packets'][0]['data'])==pkt,'reference packet identity')
    ref=run([ff,'-v','error','-f','qoa','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],f)
    dec=run([fm,'qoa-decode68',rate,ch,-17],pkt)
    need(dec==ref and len(ref)==n*ch*2,f'QOA mismatch {rate=} {ch=} {n=} {pat=}')
    cases.append(dict(rate=rate,channels=ch,pattern=pat,samples=n,wire_sha=sha(pkt),pcm_sha=sha(ref)))
 pkt=frame(44100,2,21,'noise')
 cases_bad=[('empty',44100,2,0,b''),('truncated',44100,2,0,pkt[:-1]),('trailing',44100,2,0,pkt+b'x'),('false-frame-size',44100,2,0,pkt[:6]+b'\0\0'+pkt[8:]),('zero-samples',44100,2,0,pkt[:4]+b'\0\0'+pkt[6:]),('too-many-samples',44100,2,0,pkt[:4]+b'\xff\xff'+pkt[6:]),('wrong-rate',48000,2,0,pkt),('wrong-channel-count',44100,1,0,pkt),('unsupported-channel-count',44100,3,0,pkt),('unsupported-clock',32000,2,0,pkt),('clock-overflow',44100,2,2**63-10,pkt),('oversize',44100,2,0,pkt+b'\0'*4136),('predictor-overflow',44100,2,0,pkt[:8]+bytes.fromhex('8000')*8+pkt[24:])]
 for label,rate,ch,pts,wire in cases_bad:
  q=subprocess.run([fm,'qoa-decode68',str(rate),str(ch),str(pts)],input=wire,capture_output=True,timeout=60)
  need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='QOA full-frame packet mono/stereo 1..5120 samples/channel, signed32 bounded predictor, four sample rates; no encoder/demux',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
