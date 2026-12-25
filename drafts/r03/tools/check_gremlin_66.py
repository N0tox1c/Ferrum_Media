#!/usr/bin/env python3
"""Authored bounded stereo Gremlin DPCM payloads, pinned forced raw decoder oracle."""
import argparse,random,json,subprocess
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[];ch=2
 for rate in (22050,44100):
  for pat,n in [('one',1),('byte-sweep',256),('paired-deltas',254),('noise',8448//ch),('wrap-positive-negative',4191),('lane-isolation',1536)]:
   r=random.Random(13790+rate+ch)
   if pat=='noise':planes=[r.randbytes(n) for _ in range(ch)]
   elif pat=='byte-sweep':planes=[bytes((i+lane*137)%256 for i in range(n)) for lane in range(ch)]
   elif pat=='paired-deltas':planes=[bytes(v for i in range(127) for v in (2*i+1+lane,2*i+2-lane)) for lane in range(ch)]
   elif pat=='wrap-positive-negative':
    seq=[253]*511+[254]*520+[0]*9+[255]*511+[1]*520
    planes=[bytes((seq[i%len(seq)]+lane)%256 for i in range(n)) for lane in range(ch)]
   elif pat=='lane-isolation':
    planes=[bytes(i%256 if i%(512)==lane*256+i%256 else 0 for i in range(n)) for lane in range(ch)]
   else:planes=[bytes([253 if lane==0 else 255]) for lane in range(ch)]
   wire=bytes(v for s in zip(*planes) for v in s)
   j=json.loads(run([fp,'-v','error','-f','u8','-sample_rate',rate,'-ch_layout','stereo','-show_packets','-show_data','-of','json','pipe:0'],wire))
   packets=len(j['packets'])
   need(b''.join(hexdump(pkt['data']) for pkt in j['packets'])==wire,'reference packet identity mismatch')
   ref=run([ff,'-v','error','-f','u8','-ar',rate,'-ac',ch,'-c:a','gremlin_dpcm','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],wire)
   need(len(ref)==len(wire)*2,'reference PCM extent')
   for division in (4096,257*ch,ch if n<=256 else 17*ch):
    dec=run([fm,'gremlin-decode66',rate,ch,-3,division],wire)
    need(dec==ref,f'native decode mismatch {rate=} {pat=} {ch=} {division=}')
   cases.append(dict(rate=rate,channels=ch,pattern=pat,reference_packets=packets,native_partitions=3,scalar_samples=len(ref)//2,wire_sha=sha(wire),pcm_sha=sha(ref)))
  bad=[('partial-stereo',rate,2,0,4096,bytes(3)),('mono-unqualified',rate,1,0,4096,bytes(2)),('wrong-channels',rate,3,0,4095,bytes(6)),('unsupported-rate',rate+1,2,0,4096,bytes(2)),('clock-overflow',rate,2,2**63-1,4096,bytes(2)),('packet-zero',rate,2,0,0,bytes(2)),('packet-odd',rate,2,0,3,bytes(4)),('packet-oversized',rate,2,0,4098,bytes(2)),('fixture-oversized',rate,2,0,4096,bytes(65538)),('empty',rate,2,0,4096,b'')]
  for label,*v,data in bad:
   q=subprocess.run([fm,'gremlin-decode66',*map(str,v)],input=data,capture_output=True,timeout=60)
   need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,label])
 print(json.dumps(dict(profile='Gremlin DPCM stereo 22050/44100, persistent two wrapping i16 predictors; forced packet oracle only, no GDV demux/encoder/mono claim',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
