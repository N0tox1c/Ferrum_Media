#!/usr/bin/env python3
"""Authored initial anchor + persistent DSI CIN delta stream, pinned oracle."""
import argparse,random,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 for rate in [22050,44100]:
  for pat,n,anchor in [('anchor',0,-1234),('sweep',256,0),('noise',12347,1234),('clipping',7001,32767),('zero-tail',6999,-32768),('reversal',4156,0)]:
   r=random.Random(13790+rate+n)
   seq=bytes(range(19))+bytes(range(237,256)) if pat=='zero-tail' else bytes([236])*17+bytes([19])*17 if pat=='clipping' else bytes([236,128,19,127,129,126,0,131])
   if pat=='noise':payload=r.randbytes(n)
   elif pat=='sweep':payload=bytes(range(256))
   else:payload=bytes(seq[i%len(seq)] for i in range(n))
   raw=struct.pack('<h',anchor)+payload
   j=json.loads(run([fp,'-v','error','-f','u8','-sample_rate',rate,'-ch_layout','mono','-show_packets','-show_data','-of','json','pipe:0'],raw))
   need(b''.join(hexdump(pkt['data']) for pkt in j['packets'])==raw,'reference packet identity')
   ref=run([ff,'-v','error','-f','u8','-ar',rate,'-ac',1,'-c:a','dsicinaudio','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],raw)
   need(len(ref)==(n+1)*2,'reference PCM extent')
   for size in (4096,257,17 if n>256 else 2):
    pieces=[raw[i:i+size] for i in range(0,len(raw),size)]
    wire=b''.join(struct.pack('<H',len(x))+x for x in pieces)
    dec=run([fm,'dsicin-audio-decode76',rate,1,-17],wire)
    need(dec==ref,f'native DSI CIN mismatch {pat=} {rate=} {size=}')
   cases.append(dict(rate=rate,channels=1,pattern=pat,reference_packets=len(j['packets']),native_partitions=3,scalar_samples=len(ref)//2,wire_sha=sha(raw),pcm_sha=sha(ref)))
 def pack(b):return struct.pack('<H',len(b))+b
 valid=bytes(3)
 bad=[('empty',22050,1,0,b''),('truncated-prefix',22050,1,0,b'\0'),('truncated-packet',22050,1,0,b'\x08\0abc'),('empty-packet',22050,1,0,pack(b'')),('truncated-anchor',22050,1,0,pack(bytes(1))),('oversize-packet',22050,1,0,pack(bytes(4097))),('unsupported-channel',22050,2,0,pack(valid)),('unsupported-clock',48000,1,0,pack(valid)),('clock-overflow',22050,1,2**63-2,pack(valid)),('oversized-fixture',22050,1,0,bytes(65537)),('bad-trailing-packet',22050,1,0,pack(valid)+b'\0')]
 for label,rate,ch,pts,wire in bad:
  q=subprocess.run([fm,'dsicin-audio-decode76',str(rate),str(ch),str(pts)],input=wire,capture_output=True,timeout=60)
  need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='DSI CIN audio persistent signed16 saturating mono predictor, 22.05/44.1kHz; initial LE16 anchor; no demux/encoder',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
