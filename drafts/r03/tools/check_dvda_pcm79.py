#!/usr/bin/env python3
"""Authored DVD-Audio AOB LPCM single-group packets, pinned FFmpeg9.1 oracle."""
import argparse,random,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

RC={48000:0,96000:1,192000:2,44100:8,88200:9,176400:10}
def packet(rate,ch,bits,n,pat,j,r,hlen):
 B=bits//8;lanes=n*ch
 if pat=='extrema':
  vals=[-(1<<(bits-1)),(1<<(bits-1))-1,-1,0,1,-127,127]
  pcm=b''.join(vals[(i+j)%len(vals)].to_bytes(B,'little',signed=True) for i in range(lanes))
 elif pat=='lanes':
  pcm=b''.join(((i//ch)*(1 if i%ch==0 else -1)).to_bytes(B,'little',signed=True) for i in range(lanes))
 else:pcm=r.randbytes(lanes*B)
 bc=0 if bits==16 else 2
 h=bytes([0xa0,j%32,0,hlen,0,hlen-1,0x10,bc<<4|15,RC[rate]<<4|15,0,ch-1,0x80])+bytes(hlen-8)
 wire=bytearray(h)
 if bits==16:
  for i in range(0,len(pcm),2):wire.extend([pcm[i+1],pcm[i]])
 else:
  width=2*ch
  for i in range(0,len(pcm),width*3):
   g=pcm[i:i+width*3]
   for k in range(width):wire.extend([g[k*3+2],g[k*3+1]])
   wire.extend(g[k*3] for k in range(width))
 return bytes(wire),pcm

def aob(p):
 return bytes.fromhex('000001ba4400040004010189c3f8')+b'\0\0\1\xbd'+struct.pack('>H',len(p)+8)+bytes.fromhex('8180052100010493')+p

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 for rate in RC:
  for ch in [1,2]:
   for bits in [16,24]:
    B=bits//8;fmt='s'+str(bits)+'le'
    for pat,n,repeat,hlen in [('min',2,2,8),('extrema',26,2,11),('noise',64,2,8),('lanes',160,2,11),('bound',320,2,8)]:
     r=random.Random(13790+rate+ch+n+bits);packets=[];refs=[]
     for j in range(repeat):
      p,raw=packet(rate,ch,bits,n,pat,j,r,hlen);f=aob(p)
      x=json.loads(run([fp,'-v','error','-f','mpeg','-show_packets','-show_streams','-show_data','-select_streams','a:0','-of','json','pipe:0'],f));s=x['streams'][0]
      need(s['codec_name']=='pcm_dvda' and int(s['sample_rate'])==rate and s['channels']==ch and int(s.get('bits_per_raw_sample',bits))==bits,'reference AOB codec/format identity')
      need(len(x['packets'])==1 and hexdump(x['packets'][0]['data'])==p[1:],'reference exact packet identity')
      ref=run([ff,'-v','error','-f','mpeg','-i','pipe:0','-map','0:a:0','-c:a','pcm_'+fmt,'-f',fmt,'pipe:1'],f)
      need(ref==raw,f'reference packed PCM mismatch {rate=} {ch=} {bits=}')
      packets.append(p[1:]);refs.append(ref)
     wire=b''.join(struct.pack('<H',len(x))+x for x in packets)
     dec=run([fm,'dvda-pcm-decode79',rate,ch,bits,-17],wire);ref=b''.join(refs)
     need(dec==ref,f'native DVD-Audio mismatch {rate=} {pat=} {ch=} {bits=}')
     cases.append(dict(rate=rate,channels=ch,bits=bits,pattern=pat,samples_per_packet=n,reference_packets=repeat,scalar_samples=len(ref)//B,wire_sha=sha(wire),pcm_sha=sha(ref)))
 def pack(b):return struct.pack('<H',len(b))+b
 valid=packet(48000,1,16,2,'min',0,random.Random(1),8)[0][1:]
 def change(pos,v):b=bytearray(valid);b[pos]=v;return bytes(b)
 badcases=[('empty',48000,1,16,0,b''),('truncated-prefix',48000,1,16,0,b'\0'),('truncated-packet',48000,1,16,0,b'\x08\0abc'),('empty-packet',48000,1,16,0,pack(b'')),('short-header',48000,1,16,0,pack(bytes(10))),('invalid-header-length',48000,1,16,0,pack(change(2,7))),('counter',48000,1,16,0,pack(change(0,32))),('unsupported-20bit',48000,1,20,0,pack(change(6,0x1f))),('wrong-rate',44100,1,16,0,pack(valid)),('wrong-channels',48000,2,16,0,pack(valid)),('wrong-bits',48000,1,24,0,pack(valid)),('group2-active',48000,1,16,0,pack(change(6,0))),('bad-pointer',48000,1,16,0,pack(change(4,8))),('bad-reserved',48000,1,16,0,pack(change(10,0))),('partial-lane',48000,1,16,0,pack(valid[:-1])),('unsupported-channel',48000,3,16,0,pack(valid)),('unsupported-clock',32000,1,16,0,pack(valid)),('clock-overflow',48000,1,16,2**63-2,pack(valid)),('oversized-fixture',48000,1,16,0,bytes(256*1024+1)),('bad-trailing-packet',48000,1,16,0,pack(valid)+b'\0')]
 for label,rate,ch,bits,pts,wire in badcases:
  q=subprocess.run([fm,'dvda-pcm-decode79',str(rate),str(ch),str(bits),str(pts)],input=wire,capture_output=True,timeout=60)
  need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='DVD-Audio PCM single-group mono/stereo 16/24-bit; all six rates; bounded paired sample packets; no AOB demux or encoder, 20-bit excluded (upstream ENOSYS)',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
