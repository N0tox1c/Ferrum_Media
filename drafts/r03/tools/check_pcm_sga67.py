#!/usr/bin/env python3
"""Exhaustive SGA sign-magnitude PCM wire decode. No SGA container or encoder claim."""
import argparse,json,random,subprocess
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):
  p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 for ch in [1,2]:
  for rate in [8000,22050,44100,48000]:
   for label,plane in [('all-codes',bytes(range(256))),('signed-zero',bytes([0,128])*20),('full-packet',random.Random(ch*rate).randbytes(4096//ch)),('one-frame',bytes([255]))]:
    wire=bytes(v for s in zip(plane,*([bytes(x^0x55 for x in plane)] if ch==2 else [])) for v in s)
    j=json.loads(run([fp,'-v','error','-f','u8','-sample_rate',rate,'-ch_layout',['mono','stereo'][ch-1],'-show_packets','-show_data','-of','json','pipe:0'],wire))
    need(b''.join(hexdump(pkt['data']) for pkt in j['packets'])==wire,'reference packet identity')
    ref=run([ff,'-v','error','-f','u8','-ar',rate,'-ac',ch,'-c:a','pcm_sga','-i','pipe:0','-c:a','pcm_u8','-f','u8','pipe:1'],wire)
    dec=run([fm,'decode','pcm_sga',rate,ch],wire)
    need(dec==ref and len(ref)==len(wire),'SGA decode mismatch')
    cases.append(dict(rate=rate,channels=ch,pattern=label,wire_bytes=len(wire),wire_sha=sha(wire),pcm_sha=sha(ref)))
 for label,act,rate,ch,wire in [('encoder','encode',44100,1,b'x'),('oversized','decode',48000,1,bytes(4097)),('empty','decode',8000,2,b''),('partial','decode',8000,2,b'x'),('channels','decode',48000,3,b'abc'),('rate','decode',384001,1,b'x')]:
  r=subprocess.run([fm,act,'pcm_sga',str(rate),str(ch)],input=wire,capture_output=True,timeout=60)
  need(r.returncode!=0 and not r.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='pcm_sga packet decode mono/stereo unsigned-8 PCM; no demux or encode',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
