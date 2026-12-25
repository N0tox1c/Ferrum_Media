#!/usr/bin/env python3
"""Synthetic Xan DPCM forced packet comparisons against pinned FFmpeg 9.1."""
import argparse,random,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def packet(ch,pat,n,seed):
 r=random.Random(seed)
 anchors=[r.randint(-32768,32767) for _ in range(ch)]
 if pat=='upper':anchors=[30000 if c==0 else -30000 for c in range(ch)]
 if pat=='shift-recovery':anchors=[0]*ch
 if pat=='anchor':anchors=[100 if c==0 else -10000 for c in range(ch)]
 payload=[]
 for j in range(n):
  for c in range(ch):
   if pat=='sweep':v=(j+c*137)%256
   elif pat=='shift-recovery':v=3 if j<100 else 6 if j<115 else 3 if j<220 else 0xfe
   elif pat=='upper':v=[0x7e,0x82][(j//40+c)%2]
   elif pat=='lane-isolation':v=0 if c==1 else (j*7)%256
   elif pat=='anchor':v=4 if c==0 else 0xfc
   else:v=r.randrange(256)
   payload.append(v)
 return struct.pack('<'+'h'*ch,*anchors)+bytes(payload)
def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 for ch in [1,2]:
  for rate in [22050,44100]:
   for pat,n,repeat in [('anchor',1,3),('sweep',256,4),('noise',499,4),('upper',512,2),('shift-recovery',350,3),('lane-isolation',333,3),('bound',4096//ch-2,2)]:
    packets=[packet(ch,pat,n,1287+rate+ch+r) for r in range(repeat)]
    refs=[]
    for wire in packets:
     # Transport clock deliberately chosen only to ensure a complete raw packet.
     # No resampling: the codec arithmetic is clock-independent.
     transport=192000
     j=json.loads(run([fp,'-v','error','-f','u8','-sample_rate',transport,'-ch_layout',['mono','stereo'][ch-1],'-show_packets','-show_data','-of','json','pipe:0'],wire))
     need(len(j['packets'])==1 and hexdump(j['packets'][0]['data'])==wire,'reference packet identity')
     refs.append(run([ff,'-v','error','-f','u8','-ar',transport,'-ac',ch,'-c:a','xan_dpcm','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],wire))
    wire=b''.join(struct.pack('<H',len(x))+x for x in packets)
    ref=b''.join(refs)
    dec=run([fm,'xan-dpcm-decode70',rate,ch,-17],wire)
    need(dec==ref and len(ref)==2*n*ch*repeat,f'Xan decode mismatch {rate=} {ch=} {pat=}')
    cases.append(dict(rate=rate,reference_transport_rate=transport,channels=ch,pattern=pat,samples_per_packet=n,packets=repeat,wire_sha=sha(wire),pcm_sha=sha(ref)))
 def pack(b):return struct.pack('<H',len(b))+b
 bad=[('empty',22050,1,0,b''),('truncated-prefix',22050,1,0,b'\0'),('truncated-packet',22050,1,0,b'\x08\0abc'),('empty-packet',22050,1,0,pack(b'')),('anchor-only',22050,1,0,pack(bytes(2))),('partial-stereo',22050,2,0,pack(bytes(5))),('oversize-packet',22050,1,0,pack(bytes(4097))),('unsupported-channel',22050,3,0,pack(bytes(9))),('unsupported-clock',48000,1,0,pack(bytes(3))),('clock-overflow',22050,1,2**63-1,pack(bytes(3))),('oversized-fixture',22050,1,0,bytes(65537)),('bad-trailing-packet',22050,1,0,pack(bytes(3))+b'\0')]
 for label,rate,ch,pts,wire in bad:
  q=subprocess.run([fm,'xan-dpcm-decode70',str(rate),str(ch),str(pts)],input=wire,capture_output=True,timeout=60)
  need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='Xan DPCM mono/stereo anchored interleaved packets, 22.05/44.1kHz; no AVI demux or encoder',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
