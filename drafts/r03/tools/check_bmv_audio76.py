#!/usr/bin/env python3
"""Authored old BMV stereo packets; independent pinned oracle."""
import argparse,random,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def packet(n,pat,j,r):
 b=bytearray([n])
 for k in range(n):
  c=(j*n+k)%256 if pat=='gains' else (0 if pat=='clip' else r.randrange(256))
  if pat=='gains':v=bytes([0,1,32,128,255,127,64,255])*8
  elif pat=='clip':v=bytes([127,128,64,193])*16
  elif pat=='lane':v=bytes(v for i in range(32) for v in (0,(i*17)%256))
  elif pat=='sweep':v=bytes((j*64+i)%256 for i in range(64))
  else:v=r.randbytes(64)
  b.append(c);b.extend(v)
 return bytes(b)
def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[];rate=22050;ch=2
 for pat,n,repeat in [('gains',32,8),('sweep',1,4),('noise',2,5),('noise',7,4),('clip',3,4),('lane',5,4),('bound',63,5)]:
  r=random.Random(13790+n);packets=[packet(n,pat,j,r) for j in range(repeat)]
  refs=[];transport=192000
  for raw in packets:
   j=json.loads(run([fp,'-v','error','-f','u8','-sample_rate',transport,'-ch_layout','stereo','-show_packets','-show_data','-of','json','pipe:0'],raw))
   need(len(j['packets'])==1 and hexdump(j['packets'][0]['data'])==raw,'reference packet identity')
   ref=run([ff,'-v','error','-f','u8','-ar',transport,'-ac',ch,'-c:a','bmv_audio','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],raw)
   need(len(ref)==n*32*ch*2,'reference PCM extent')
   refs.append(ref)
  wire=b''.join(struct.pack('<H',len(x))+x for x in packets)
  dec=run([fm,'bmv-audio-decode76',rate,ch,-17],wire);ref=b''.join(refs)
  need(dec==ref,f'native BMV mismatch {pat=} {n=}')
  cases.append(dict(rate=rate,reference_transport_rate=transport,channels=ch,pattern=pat,blocks_per_packet=n,reference_packets=repeat,scalar_samples=len(ref)//2,wire_sha=sha(wire),pcm_sha=sha(ref)))
 def pack(b):return struct.pack('<H',len(b))+b
 valid=bytes([1])+bytes(65)
 bad=[('empty',22050,2,0,b''),('truncated-prefix',22050,2,0,b'\0'),('truncated-packet',22050,2,0,b'\x08\0abc'),('empty-packet',22050,2,0,pack(b'')),('zero-count',22050,2,0,pack(bytes(1))),('short-block',22050,2,0,pack(valid[:-1])),('trailing-byte',22050,2,0,pack(valid+b'\0')),('count-mismatch',22050,2,0,pack(bytes([2])+valid[1:])),('oversize-packet',22050,2,0,pack(bytes([64])+bytes(4160))),('unsupported-channel',22050,1,0,pack(valid)),('unsupported-clock',48000,2,0,pack(valid)),('clock-overflow',22050,2,2**63-2,pack(valid)),('oversized-fixture',22050,2,0,bytes(65537)),('bad-trailing-packet',22050,2,0,pack(valid)+b'\0')]
 for label,rate,ch,pts,wire in bad:
  q=subprocess.run([fm,'bmv-audio-decode76',str(rate),str(ch),str(pts)],input=wire,capture_output=True,timeout=60)
  need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='Discworld II BMV stereo 22050Hz, 65-byte gain blocks, 32 frames/block; no BMV demux/encoder',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
