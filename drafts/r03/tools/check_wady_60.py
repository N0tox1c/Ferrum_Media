#!/usr/bin/env python3
"""Authored bounded WADY DPCM payloads; forced FFmpeg9.1 packet oracle, not WADY demux."""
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
 for rate in (22050,44100):
  for ch in (1,2):
   for pat,n in [('one',1),('byte-sweep',256),('absolute-delta',256),('noise',8448//ch),('wide-positive-negative-recovery',4191),('scale-cooldown',1536)]:
    r=random.Random(13790+rate+ch)
    if pat=='noise':planes=[r.randbytes(n) for _ in range(ch)]
    elif pat=='byte-sweep':planes=[bytes((i+lane*137)%256 for i in range(n)) for lane in range(ch)]
    elif pat=='absolute-delta':planes=[bytes(c for i in range(128) for c in (128+64*lane,i)) for lane in range(ch)]
    elif pat=='wide-positive-negative-recovery':
     seq=[191]+[63]*511+[127]*520+[192]+[127]*511+[63]*520
     planes=[bytes((seq[i%len(seq)]+64*lane)%256 for i in range(n)) for lane in range(ch)]
    elif pat=='scale-cooldown':
     seq=[127]*50+[0]*88+[63]*50+[128]*88
     for magnitude in range(128):seq += [127]*8+[magnitude]*8+[0]*8
     planes=[bytes((seq[i%len(seq)]+lane*64)%256 for i in range(n)) for lane in range(ch)]
    else:planes=[bytes([0xbf if lane==0 else 0xc0]) for lane in range(ch)]
    wire=bytes(v for s in zip(*planes) for v in s)
    j=json.loads(run([fp,'-v','error','-f','u8','-sample_rate',rate,'-ch_layout','mono' if ch==1 else 'stereo','-show_packets','-show_data','-of','json','pipe:0'],wire))
    packets=len(j['packets'])
    need(b''.join(hexdump(pkt['data']) for pkt in j['packets'])==wire,'reference packet identity mismatch')
    ref=run([ff,'-v','error','-f','u8','-ar',rate,'-ac',ch,'-c:a','wady_dpcm','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],wire)
    need(len(ref)==len(wire)*2,'reference PCM extent')
    for division in (4096,257*ch,ch if n<=256 else 17*ch):
     dec=run([fm,'wady-decode60',rate,ch,-3,division],wire)
     need(dec==ref,f'native decode mismatch {rate=} {pat=} {ch=} {division=}')
    cases.append(dict(rate=rate,channels=ch,pattern=pat,reference_packets=packets,native_partitions=3,scalar_samples=len(ref)//2,wire_sha=sha(wire),pcm_sha=sha(ref)))
  bad=[('partial-stereo',rate,2,0,4096,bytes(3)),('wrong-channels',rate,3,0,4095,bytes(6)),('unsupported-rate',rate+1,1,0,4096,bytes(1)),('clock-overflow',rate,1,2**63-1,4096,bytes(1)),('packet-zero',rate,1,0,0,bytes(1)),('packet-oversized',rate,1,0,4097,bytes(1)),('fixture-oversized',rate,1,0,4096,bytes(65537)),('empty',rate,1,0,4096,b'')]
  for label,*v,data in bad:
   q=subprocess.run([fm,'wady-decode60',*map(str,v)],input=data,capture_output=True,timeout=60)
   need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,label])
 print(json.dumps(dict(profile='WADY 22050/44100 mono/stereo absolute/delta, persistent wide checked predictor and saturated PCM; no WADY demux or encode',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
