#!/usr/bin/env python3
"""Exhaustive nearest VIDC encode; independent FFmpeg9.1 decoder crossread."""
import argparse,json,struct,subprocess
from pathlib import Path
from check_pcm_wire13 import digest,run

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg'):
  p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff=a.candidate.resolve(),a.ffmpeg.resolve()
 for path,pin in [(fm,a.candidate_sha),(ff,a.ffmpeg_sha)]:
  if digest(path.read_bytes())!=pin:raise ValueError('hash mismatch')
 if not run([ff,'-version']).startswith(b'ffmpeg version 9.1 '):raise ValueError('oracle')
 def dec(w,rate,ch):return run([ff,'-v','error','-f','vidc','-ar',rate,'-ac',ch,'-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],w)
 def vals(x):return struct.unpack('<'+'h'*(len(x)//2),x)
 # The decoder's complete level table is an independent oracle for nearest-code selection.
 levels=vals(dec(bytes(range(256)),48000,1))
 expected=[]
 for x in range(-32768,32768):
  c=min(range(256),key=lambda c:(abs(x-levels[c]),abs(levels[c]),c))
  expected.append(c)
 expected=bytes(expected)
 src=struct.pack('<65536h',*range(-32768,32768));cases=[];rejected=[]
 for rate in [8000,44100,48000,96000]:
  for ch in [1,2]:
   wires=[];pcms=[]
   # CLI block cap is 4096 bytes, exactly 2048 lanes per block.
   for i in range(0,len(src),4096):
    raw=src[i:i+4096];wire=run([fm,'encode','pcm_vidc',rate,ch],raw)
    if wire!=expected[i//2:i//2+2048]:raise ValueError('nearest encoder mismatch')
    ref=dec(wire,rate,ch);native=run([fm,'decode','pcm_vidc',rate,ch],wire)
    if ref!=native or len(ref)!=len(raw):raise ValueError('crossdecode mismatch')
    wires.append(wire);pcms.append(native)
   w=b''.join(wires);d=b''.join(pcms);err=max(abs(x-y) for x,y in zip(vals(src),vals(d)))
   if err>644:raise ValueError('quantization bound')
   cases.append(dict(rate=rate,channels=ch,lanes=65536,blocks=len(wires),max_abs=err,encoded_sha=digest(w),decoded_sha=digest(d)))
 for label,rate,ch,data in [('empty',48000,1,b''),('partial',48000,1,b'x'),('partial-stereo',48000,2,b'xx'),('bad-ch',48000,3,b'x'*6),('oversize',48000,1,b'x'*4098),('bad-rate',384001,1,b'xx')]:
  r=subprocess.run([fm,'encode','pcm_vidc',str(rate),str(ch)],input=data,capture_output=True,timeout=30)
  if r.returncode==0 or r.stdout:raise ValueError('bad input accepted: '+label)
  rejected.append(label)
 # Document frozen FFmpeg encode deviation rather than assert false byte parity.
 sentinel=struct.pack('<3h',-32768,0,32767)
 ffwire=run([ff,'-v','error','-f','s16le','-ar',48000,'-ac',1,'-i','pipe:0','-c:a','pcm_vidc','-f','vidc','pipe:1'],sentinel)
 print(json.dumps(dict(profile='VIDC S16LE mono/stereo nearest magnitude encoder; external decoder cross-read only, FFmpeg encoder bytes not equivalent',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases,rejected=rejected,ffmpeg_encoder_sentinel_hex=ffwire.hex(),ffmpeg_encoder_reconstruction=vals(dec(ffwire,48000,1))),indent=2))
if __name__=='__main__':main()
