#!/usr/bin/env python3
"""Authored bounded MTAF stereo blocks, forced pinned 9.1 decoder with WAVE alignment."""
import argparse,random,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def block(pat,n,j,r):
 if pat=='anchor':indexes=[0,0];samples=[1234,-2345]
 elif pat=='sweep':indexes=[j%32,31-j%32];samples=[0,0]
 elif pat=='clipping':indexes=[31,31];samples=[32760,-32760]
 else:indexes=[r.randrange(32),r.randrange(32)];samples=[r.randint(-32768,32767),r.randint(-32768,32767)]
 b=bytearray(16);struct.pack_into('<HH',b,4,*indexes);struct.pack_into('<h',b,8,samples[0]);struct.pack_into('<h',b,12,samples[1])
 for c in range(2):
  if pat=='anchor':v=bytes(n)
  elif pat=='sweep':v=bytes((j*16+i+c*97)%256 for i in range(n))
  elif pat=='clipping':v=bytes([0x77 if c==0 else 0xff])*n
  elif pat=='isolation':v=bytes(n) if c==1 else r.randbytes(n)
  else:v=r.randbytes(n)
  b.extend(v)
 return bytes(b)

def wave(rate,align,raw):
 fmt=struct.pack('<HHIIHHHHI',0xfffe,2,rate,rate*align//max(1,align-16),align,4,22,4,3)+struct.pack('<I',0x11)+bytes.fromhex('00001000800000aa00389b71')
 body=b'WAVEfmt '+struct.pack('<I',len(fmt))+fmt+b'data'+struct.pack('<I',len(raw))+raw
 return b'RIFF'+struct.pack('<I',len(body))+body
def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 for rate in [22050,32000,44100,48000]:
  for pat,n,repeat in [('anchor',1,3),('sweep',128,32),('noise',91,4),('clipping',113,3),('isolation',71,3),('bound',2040,5)]:
   r=random.Random(13790+rate+n);blocks=[block(pat,n,j,r) for j in range(repeat)];raw=b''.join(blocks);f=wave(rate,len(blocks[0]),raw)
   j=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_data','-of','json','pipe:0'],f));s=j['streams'][0]
   need(int(s['sample_rate'])==rate and s['channels']==2 and s['channel_layout']=='stereo','reference WAVE channel identity')
   need(b''.join(hexdump(pkt['data']) for pkt in j['packets'])==raw,'reference demux packet identity')
   ref=run([ff,'-v','error','-c:a','adpcm_mtaf','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],f)
   need(len(ref)==n*repeat*8,'reference PCM extent')
   wire=b''.join(struct.pack('<H',len(x))+x for x in blocks)
   dec=run([fm,'mtaf-decode80',rate,2,-17],wire)
   need(dec==ref,f'native MTAF mismatch {rate=} {pat=}')
   cases.append(dict(rate=rate,channels=2,pattern=pat,coded_bytes_per_lane=n,blocks=repeat,reference_packets=len(j['packets']),scalar_samples=len(ref)//2,wire_sha=sha(raw),pcm_sha=sha(ref)))
 def pack(b):return struct.pack('<H',len(b))+b
 valid=bytes(18)
 bad=[('empty',22050,2,0,b''),('truncated-prefix',22050,2,0,b'\0'),('truncated-packet',22050,2,0,b'\x08\0abc'),('empty-packet',22050,2,0,pack(b'')),('header-only',22050,2,0,pack(bytes(16))),('partial-plane',22050,2,0,pack(bytes(17))),('oversize-packet',22050,2,0,pack(bytes(4098))),('index-high',22050,2,0,pack(bytes(4)+b'\x20\0'+bytes(12))),('invalid-second-lane',22050,2,0,pack(bytes(6)+b'\x20\0'+bytes(10))),('ancillary',22050,2,0,pack(b'\x01'+bytes(17))),('reserved',22050,2,0,pack(bytes(10)+b'\x01'+bytes(7))),('unsupported-channel',22050,1,0,pack(valid)),('unsupported-clock',8000,2,0,pack(valid)),('clock-overflow',22050,2,2**63-2,pack(valid)),('oversized-fixture',22050,2,0,bytes(65537)),('bad-trailing-packet',22050,2,0,pack(valid)+b'\0')]
 for label,rate,ch,pts,wire in bad:
  q=subprocess.run([fm,'mtaf-decode80',str(rate),str(ch),str(pts)],input=wire,capture_output=True,timeout=60)
  need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='MTAF independently anchored stereo lane planes, 32 step states, 22.05/32/44.1/48kHz; no MTAF demux or encoder',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
