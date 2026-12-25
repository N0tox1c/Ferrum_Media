#!/usr/bin/env python3
"""Authored XMD complete blocks; exact pinned FFmpeg9.1 forced packet oracle."""
import argparse,random,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def block(ch,pat,j,r):
 a=[]
 for c in range(ch):
  if pat=='anchor':h=(1234 if c==0 else -2345,-1200 if c==0 else 2100,0);d=bytes(15)
  elif pat=='sweep':h=(0,0,1+j*257);d=bytes((j*15+i+c*99)%256 for i in range(15))
  elif pat=='wrap':h=(32767,-32768,[0,1,32768,65535][j%4]);d=bytes([0x7f,0x88,0x11]*5)
  elif pat=='isolation':h=(0,0,0 if c==1 else 513);d=r.randbytes(15)
  else:h=(r.randint(-32768,32767),r.randint(-32768,32767),r.randrange(65536));d=r.randbytes(15)
  a.append(struct.pack('<hhH',*h)+d)
 return b''.join(a)
def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 for rate in [22050,24000,32000,44100,48000]:
  for ch in [1,2]:
   for pat,n in [('anchor',1),('sweep',18),('noise',19),('wrap',32),('isolation',8),('bound',4096//(21*ch))]:
    r=random.Random(13790+rate+ch+n);blocks=[block(ch,pat,j,r) for j in range(n)];raw=b''.join(blocks)
    transport=192000
    j=json.loads(run([fp,'-v','error','-f','u8','-sample_rate',transport,'-ch_layout',['mono','stereo'][ch-1],'-show_packets','-show_data','-of','json','pipe:0'],raw))
    need(len(j['packets'])==1 and hexdump(j['packets'][0]['data'])==raw,'reference packet identity')
    ref=run([ff,'-v','error','-f','u8','-ar',transport,'-ac',ch,'-c:a','adpcm_xmd','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],raw)
    need(len(ref)==n*32*ch*2,'reference PCM extent')
    for division in (n,1,min(n,7)):
     pieces=[b''.join(blocks[i:i+division]) for i in range(0,n,division)]
     wire=b''.join(struct.pack('<H',len(x))+x for x in pieces)
     dec=run([fm,'xmd-decode74',rate,ch,-17],wire)
     need(dec==ref,f'native XMD mismatch {rate=} {pat=} {ch=} {division=}')
    cases.append(dict(rate=rate,reference_transport_rate=transport,channels=ch,pattern=pat,blocks=n,reference_packets=1,native_partitions=3,scalar_samples=len(ref)//2,wire_sha=sha(raw),pcm_sha=sha(ref)))
 def pack(b):return struct.pack('<H',len(b))+b
 valid=bytes(21)
 bad=[('empty',24000,1,0,b''),('truncated-prefix',24000,1,0,b'\0'),('truncated-packet',24000,1,0,b'\x08\0abc'),('empty-packet',24000,1,0,pack(b'')),('partial-block',24000,1,0,pack(bytes(20))),('trailing-byte',24000,1,0,pack(bytes(22))),('partial-stereo',24000,2,0,pack(bytes(21))),('oversize-packet',24000,1,0,pack(bytes(4116))),('unsupported-channel',24000,3,0,pack(bytes(63))),('unsupported-clock',8000,1,0,pack(valid)),('clock-overflow',24000,1,2**63-2,pack(valid)),('oversized-fixture',24000,1,0,bytes(65537)),('bad-trailing-packet',24000,1,0,pack(valid)+b'\0')]
 for label,rate,ch,pts,wire in bad:
  q=subprocess.run([fm,'xmd-decode74',str(rate),str(ch),str(pts)],input=wire,capture_output=True,timeout=60)
  need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='XMD 21-byte/lane independent blocks, 32 frames, wrapping i16, mono/stereo 22.05/24/32/44.1/48kHz; no container/encoder',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
