#!/usr/bin/env python3
"""Authored AGM complete packets, exact forced FFmpeg9.1 oracle."""
import argparse,random,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def packet(ch,pat,n,j,r):
 if pat=='anchor':steps=[0]*ch;samples=[1234,-2345][:ch]
 elif pat=='sweep':steps=[0,24576][:ch] if j%2==0 else [24576,0][:ch];samples=[0]*ch
 elif pat=='clipping':steps=[24576]*ch;samples=[32760,-32760][:ch]
 elif pat=='scale-edge':steps=[[0,1,126,127,24576][j%5]]*ch;samples=[-32768,32767][:ch]
 else:steps=[r.randrange(24577) for _ in range(ch)];samples=[r.randint(-32768,32767) for _ in range(ch)]
 b=struct.pack('<'+'h'*ch+'H'*ch,*samples,*steps)
 if pat=='anchor':v=bytes(n)
 elif pat=='sweep':v=bytes((j*128+i)%256 for i in range(n))
 elif pat=='clipping':v=bytes([0xf7 if ch==2 else 0xff])*n
 elif pat=='isolation':v=bytes(r.randrange(16) if ch==2 else r.randrange(256) for _ in range(n))
 else:v=r.randbytes(n)
 return b+v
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
   for pat,n,repeat in [('anchor',2,3),('sweep',256,3),('noise',998,4),('clipping',96,2),('isolation',612,3),('scale-edge',128,5),('bound',4096-4*ch,2)]:
    r=random.Random(13790+rate+ch+n);packets=[packet(ch,pat,n,j,r) for j in range(repeat)]
    refs=[];transport=192000
    for raw in packets:
     j=json.loads(run([fp,'-v','error','-f','u8','-sample_rate',transport,'-ch_layout',['mono','stereo'][ch-1],'-show_packets','-show_data','-of','json','pipe:0'],raw))
     need(len(j['packets'])==1 and hexdump(j['packets'][0]['data'])==raw,'reference packet identity')
     ref=run([ff,'-v','error','-f','u8','-ar',transport,'-ac',ch,'-c:a','adpcm_agm','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],raw)
     need(len(ref)==n*4,'reference PCM extent')
     refs.append(ref)
    wire=b''.join(struct.pack('<H',len(x))+x for x in packets)
    dec=run([fm,'agm-decode75',rate,ch,-17],wire);ref=b''.join(refs)
    need(dec==ref,f'native AGM mismatch {rate=} {pat=} {ch=}')
    cases.append(dict(rate=rate,reference_transport_rate=transport,channels=ch,pattern=pat,coded_bytes_per_packet=n,reference_packets=repeat,scalar_samples=len(ref)//2,wire_sha=sha(wire),pcm_sha=sha(ref)))
 def pack(b):return struct.pack('<H',len(b))+b
 valid=bytes(12)
 bad=[('empty',24000,1,0,b''),('truncated-prefix',24000,1,0,b'\0'),('truncated-packet',24000,1,0,b'\x08\0abc'),('empty-packet',24000,1,0,pack(b'')),('header-only',24000,1,0,pack(bytes(4))),('partial-stereo',24000,2,0,pack(bytes(7))),('oversize-packet',24000,1,0,pack(bytes(4100))),('step-high',24000,1,0,pack(bytes(2)+b'\x01\x60'+bytes(4))),('negative-step',24000,1,0,pack(bytes(2)+b'\xff\xff'+bytes(4))),('invalid-second-lane',24000,2,0,pack(bytes(6)+b'\x01\x60'+bytes(4))),('unsupported-channel',24000,3,0,pack(bytes(396))),('unsupported-clock',8000,1,0,pack(valid)),('clock-overflow',24000,1,2**63-2,pack(valid)),('oversized-fixture',24000,1,0,bytes(65537)),('bad-trailing-packet',24000,1,0,pack(valid)+b'\0')]
 for label,rate,ch,pts,wire in bad:
  q=subprocess.run([fm,'agm-decode75',str(rate),str(ch),str(pts)],input=wire,capture_output=True,timeout=60)
  need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='AGM packet differential signed samples and nonnegative initial steps, nibble interleaved, mono/stereo 22.05/24/32/44.1/48kHz; no container/encoder',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
