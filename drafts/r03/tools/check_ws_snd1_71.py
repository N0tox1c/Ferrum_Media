#!/usr/bin/env python3
"""Authored command packets for the independent Westwood SND1 decoder."""
import argparse,random,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def packet(n,wire):
 return struct.pack('<HH',n,len(wire))+wire
def fixtures(rate):
 r=random.Random(27723+rate)
 yield 'literal',[packet(n,r.randbytes(n)) for n in (1,19,256,1024,4092)]
 yield 'two-bit-all-codes',[packet(4*64,bytes([63])+bytes(range(x,x+64))) for x in range(0,256,64)]
 yield 'four-bit-all-codes',[packet(2*64,bytes([127])+bytes(range(x,x+64))) for x in range(0,256,64)]
 yield 'immediate-deltas',[packet(65,bytes([0xa0+j,0xff])) for j in range(32)]
 yield 'runs',[packet(n,bytes([0xc0+n-1])) for n in (2,3,7,32,63,64)]
 yield 'run-bound',[packet(4096,bytes([0xff])*64)]
 yield 'copy-lists',[packet(n+64,bytes([0x80+n-1])+r.randbytes(n)+bytes([0xff])) for n in (1,2,7,16,31,32)]
 yield 'clamp',[packet(512,bytes([63])+bytes([0])*64+bytes([63])+bytes([255])*64),packet(256,bytes([127])+bytes([0])*64+bytes([127])+bytes([255])*64)]
 yield 'mixed',[packet(36,b'\x80\x01\x40\xf0\x00\xe4\xaf\xbf\xda'),packet(134,b'\xff\x80\xfe\xaf\x40\xff\x00\xff\xbf\xfc')]
def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 for rate in [11025,22050]:
  for pat,packets in fixtures(rate):
   refs=[]
   for wire in packets:
    n=int.from_bytes(wire[:2],'little')
    transport=192000
    j=json.loads(run([fp,'-v','error','-f','u8','-sample_rate',transport,'-ch_layout','mono','-show_packets','-show_data','-of','json','pipe:0'],wire))
    need(len(j['packets'])==1 and hexdump(j['packets'][0]['data'])==wire,'reference packet identity')
    ref=run([ff,'-v','error','-f','u8','-ar',transport,'-ac',1,'-c:a','ws_snd1','-i','pipe:0','-c:a','pcm_u8','-f','u8','pipe:1'],wire)
    need(len(ref)==n,f'{pat} expected {n}, reference emits {len(ref)}')
    refs.append(ref)
   wire=b''.join(struct.pack('<H',len(x))+x for x in packets)
   ref=b''.join(refs)
   dec=run([fm,'ws-snd1-decode71',rate,1,-17],wire)
   need(dec==ref,f'SND1 mismatch {rate=} {pat=}')
   cases.append(dict(rate=rate,reference_transport_rate=transport,channels=1,pattern=pat,samples=len(ref),packets=len(packets),wire_sha=sha(wire),pcm_sha=sha(ref)))
 def pack(b):return struct.pack('<H',len(b))+b
 bad=[('empty',22050,1,0,b''),('truncated-prefix',22050,1,0,b'\0'),('truncated-packet',22050,1,0,b'\x08\0abc'),('empty-packet',22050,1,0,pack(b'')),('header-only',22050,1,0,pack(bytes(4))),('invalid-declaration',22050,1,0,pack(b'\x04\0\x03\0\x03')),('oversize-output',22050,1,0,pack(packet(4097,b'\xff'))),('command-overrun',22050,1,0,pack(packet(5,b'\xff'))),('command-short-input',22050,1,0,pack(packet(12,b'\x02\x00'))),('short-output',22050,1,0,pack(packet(6,b'\xc3'))),('trailing-command',22050,1,0,pack(packet(4,b'\xc3\xc1'))),('unsupported-channel',22050,2,0,pack(packet(4,b'\xc3'))),('unsupported-clock',48000,1,0,pack(packet(4,b'\xc3'))),('clock-overflow',22050,1,2**63-2,pack(packet(4,b'\xc3'))),('oversized-fixture',22050,1,0,bytes(65537))]
 for label,rate,ch,pts,wire in bad:
  q=subprocess.run([fm,'ws-snd1-decode71',str(rate),str(ch),str(pts)],input=wire,capture_output=True,timeout=60)
  need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='Westwood SND1 mono U8, 11.025/22.05kHz, exact bounded packets 4096 PCM bytes; no AUD demux/encoder',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
