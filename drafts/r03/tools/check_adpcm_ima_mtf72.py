#!/usr/bin/env python3
"""Authored adaptive MTF code streams, raw forced FFmpeg9.1 oracle."""
import argparse,random,json,subprocess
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
 for rate in [22050,32000,44100,48000]:
  for ch in [1,2]:
   for pat,n in [('one',1),('sweep',256),('noise',8349),('upper-lower',4096),('isolation',2049),('adaptation',777)]:
    r=random.Random(13790+rate+ch)
    seq=(bytes([0])*200+bytes([0xff])*200+bytes([0x88])*150+bytes([0x77])*150+b'\x08\x80\xff\x00') if pat=='upper-lower' else bytes([0x03,0x6a,0xc1,0x07,0xff,0x39,0x88,0x44,0x56,0x11,0x23])
    def code(c,i):
     if pat=='one':return [0x00,0xff][c]
     if pat=='sweep':return (i+c*137)%256
     if pat=='noise':return r.randrange(256)
     if pat=='isolation':return 0x88 if c==1 else i%256
     return seq[(i+c*111)%len(seq)]
    wire=bytes(code(c,i) for i in range(n) for c in range(ch))
    j=json.loads(run([fp,'-v','error','-f','u8','-sample_rate',rate,'-ch_layout',['mono','stereo'][ch-1],'-show_packets','-show_data','-of','json','pipe:0'],wire))
    need(b''.join(hexdump(pkt['data']) for pkt in j['packets'])==wire,'reference packet identity')
    ref=run([ff,'-v','error','-f','u8','-ar',rate,'-ac',ch,'-c:a','adpcm_ima_mtf','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],wire)
    need(len(ref)==len(wire)*4,'reference PCM extent')
    for division in (4096,257,1 if n<=256 else 17):
     dec=run([fm,'mtf-decode72',rate,ch,-3,division],wire)
     need(dec==ref,f'native decode mismatch {rate=} {pat=} {ch=} {division=}')
    cases.append(dict(rate=rate,channels=ch,pattern=pat,reference_packets=len(j['packets']),native_partitions=3,scalar_samples=len(ref)//2,wire_sha=sha(wire),pcm_sha=sha(ref)))
 for label,rate,ch,pts,part,wire in [('empty',22050,1,0,1,b''),('partial-stereo',22050,2,0,1,b'\x00'),('unsupported-channel',22050,3,0,1,bytes(3)),('unsupported-rate',8000,1,0,1,bytes(1)),('clock-overflow',22050,1,2**63-1,1,bytes(1)),('oversize-partition',22050,1,0,4097,bytes(4097)),('zero-partition',22050,1,0,0,bytes(1)),('oversize-fixture',22050,1,0,4096,bytes(65537))]:
  q=subprocess.run([fm,'mtf-decode72',str(rate),str(ch),str(pts),str(part)],input=wire,capture_output=True,timeout=60)
  need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='MTF adaptive PCM mono/stereo, 22.05/32/44.1/48kHz high nibble and interleaved channel bytes; persistent history, no container/encoder',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
