#!/usr/bin/env python3
"""Synthetic LXF 20-bit packet decode. PCM byte oracle + distinct mathematical gold."""
import argparse,json,random,subprocess
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):
  p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 for ch in [1,2]:
  for rate in [32000,44100,48000]:
   for label,npairs in [('edges',8),('walk',20),('noise',96),('one-pair',1),('upper-bound',512//ch)]:
    rnd=random.Random(ch*rate+npairs)
    def value(c,i):
     if label=='edges':return [0,1,0x80000,0x7ffff,0xfffff,0x55555,0xaaaaa,0xff][(c+i)%8]
     if label=='walk':return (1<<((i+c)%20))^(0xfffff if i>=20 else 0)
     return rnd.getrandbits(20)
    planes=[[value(c,i) for i in range(2*npairs)] for c in range(ch)]
    wire=b''.join((lo|(hi<<20)).to_bytes(5,'little') for plane in planes for lo,hi in zip(plane[::2],plane[1::2]))
    gold=b''.join(((v<<12)|(v>>8)).to_bytes(4,'little') for row in zip(*planes) for v in row)
    # Force raw demux to put the authored payload in one packet. Using a
    # higher *input* sample rate (not resampling) raises its default packet size.
    demuxrate=192000 if label=='upper-bound' else rate
    j=json.loads(run([fp,'-v','error','-f','u8','-sample_rate',demuxrate,'-ch_layout',['mono','stereo'][ch-1],'-show_packets','-show_data','-of','json','pipe:0'],wire))
    need(len(j['packets'])==1 and hexdump(j['packets'][0]['data'])==wire,'reference packet identity')
    ref=run([ff,'-v','error','-f','u8','-ar',demuxrate,'-ac',ch,'-c:a','pcm_lxf','-i','pipe:0','-c:a','pcm_s32le','-f','s32le','pipe:1'],wire)
    dec=run([fm,'decode','pcm_lxf',rate,ch],wire)
    need(dec==ref==gold,'LXF decode mismatch')
    cases.append(dict(rate=rate,reference_transport_rate=demuxrate,channels=ch,pattern=label,wire_bytes=len(wire),wire_sha=sha(wire),pcm_sha=sha(ref)))
 for label,act,rate,ch,wire in [('encoder','encode',44100,1,bytes(8)),('oversized','decode',48000,1,bytes(2565)),('empty','decode',48000,2,b''),('partial','decode',48000,2,bytes(5)),('channels','decode',48000,3,bytes(15)),('rate','decode',8000,1,bytes(5))]:
  r=subprocess.run([fm,act,'pcm_lxf',str(rate),str(ch)],input=wire,capture_output=True,timeout=60)
  need(r.returncode!=0 and not r.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='LXF 20-bit pairwise planar packets to interleaved S32LE; no LXF demux or encoder',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
