#!/usr/bin/env python3
"""Authored RoQ audio chunks; native packet decoder, no container/encoder claim."""
import argparse,random,tempfile,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump
def chunk(ch,anchor,data):
 return struct.pack('<HIH',0x101f+ch,len(data),anchor)+data
def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 with tempfile.TemporaryDirectory() as td:
  f=Path(td)/'authored.roq'
  for ch in (1,2):
   for anchor in (0,0x1234,0x7fff,0x8000,0xffff):
    for pat,n in [('one',1),('all-byte',256),('noise',2048),('saturation',1021)]:
     r=random.Random(13790+anchor+ch)
     if pat=='noise':payload=r.randbytes(n*ch)
     elif pat=='all-byte':payload=bytes((i//ch+137*(i%ch))%256 for i in range(n*ch))
     elif pat=='saturation':payload=bytes((127,127,255,255,128,0,127,255)[(i//(ch*7)+i%ch)%8] for i in range(n*ch))
     else:payload=bytes([0x7f,0xff][:ch])
     packets=[chunk(ch,anchor,payload),chunk(ch,anchor^0xdead,payload[::-1]),chunk(ch,anchor^0x5a5a,bytes(ch))]
     wire=b''.join(packets)
     f.write_bytes(struct.pack('<HIH',0x1084,0xffffffff,30)+wire)
     j=json.loads(run([fp,'-v','error','-f','roq','-show_packets','-show_streams','-show_data','-of','json',f]))
     info=j['streams'][0]
     need(info['codec_name']=='roq_dpcm' and int(info['sample_rate'])==22050 and info['channels']==ch and [hexdump(pkt['data']) for pkt in j['packets']]==packets,'RoQ codec/packet identity mismatch')
     ref=run([ff,'-v','error','-f','roq','-i',f,'-map','0:a:0','-c:a','pcm_s16le','-f','s16le','pipe:1'])
     need(len(ref)==(2*n+1)*ch*2,'PCM extent mismatch')
     native=run([fm,'roq-dpcm-decode52',22050,ch,-7],wire)
     need(ref==native,'native mismatch')
     cases.append(dict(channels=ch,anchor=anchor,pattern=pat,packets=3,scalar_samples=len(ref)//2,wire_sha=sha(wire),pcm_sha=sha(ref)))
   good=chunk(ch,0,bytes(ch))
   bad=[('bad-rate',22051,ch,0,good),('bad-channels',22050,3,0,good),('overflow',22050,ch,2**63-1,good),('short-header',22050,ch,0,good[:7]),('empty',22050,ch,0,b''),('truncated',22050,ch,0,good[:-1]),('trailing',22050,ch,0,good+b'x'),('wrong-type',22050,ch,0,chunk(3-ch,0,bytes(ch))),('zero-payload',22050,ch,0,chunk(ch,0,b'')),('oversize-chunk',22050,ch,0,chunk(ch,0,bytes(4098))),('huge-declared',22050,ch,0,good[:2]+b'\xff'*4+good[6:]),('oversize-fixture',22050,ch,0,good*8000)]
   if ch==2:bad.append(('partial-stereo',22050,ch,0,chunk(ch,0,bytes(3))))
   for label,rate,channels,pts,data in bad:
    q=subprocess.run([fm,'roq-dpcm-decode52',str(rate),str(channels),str(pts)],input=data,capture_output=True,timeout=60)
    need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([ch,label])
 print(json.dumps(dict(profile='RoQ DPCM mono/stereo 22050Hz audio chunks, per-chunk signed anchors and saturated square deltas, no container/encoder',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
