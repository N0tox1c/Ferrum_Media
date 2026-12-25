#!/usr/bin/env python3
"""DVD LPCM 20-bit D/E: authored independent VOB packets and native encode cross-read.
FFmpeg9.1 encoder emits 24-bit for S32 even with bits_per_raw_sample=20; no 20-bit
encoder wire parity claim. FFmpeg20-bit decode is the independent interoperability oracle.
"""
import argparse,random,json,subprocess,tempfile,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def authored(vals,rate,ch):
 wire=bytearray([0x0c,0x40|(0 if rate==48000 else 0x10)|(ch-1),0x80])
 lanes=2*ch
 for i in range(0,len(vals),lanes):
  g=vals[i:i+lanes]
  wire.extend(b''.join(((v&0xfffff)>>4).to_bytes(2,'big') for v in g))
  wire.extend(((g[j]&15)<<4)|(g[j+1]&15) for j in range(0,lanes,2))
 return bytes(wire)

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 with tempfile.TemporaryDirectory() as td:
  f=Path(td)/'authored.vob'
  def carrier(wire,rate,ch):
   # Produce an ordinary mono 16-bit VOB carrier with an exactly equal-size
   # single contiguous payload. Replace just that independently located payload;
   # no PS length or layout mutation is needed. Probe actual authored codec.
   dummy=random.Random(92164+len(wire)).randbytes(len(wire)-3)
   run([ff,'-v','error','-y','-f','s16le','-ar',rate,'-ac',1,'-i','pipe:0','-c:a','pcm_dvd','-f','vob',f],dummy)
   j=json.loads(run([fp,'-v','error','-select_streams','a','-show_packets','-show_data','-of','json',f]))
   need(len(j['packets'])==1,'carrier split')
   old=hexdump(j['packets'][0]['data']);raw=f.read_bytes()
   need(len(old)==len(wire) and raw.count(old)==1,'carrier payload identity')
   f.write_bytes(raw.replace(old,wire))
   j=json.loads(run([fp,'-v','error','-select_streams','a','-show_packets','-show_data','-show_streams','-of','json',f]))
   s=j['streams'][0]
   need(s['codec_name']=='pcm_dvd' and int(s['sample_rate'])==rate and s['channels']==ch and int(s['bits_per_raw_sample'])==20,'authored 20-bit descriptor mismatch')
   need(len(j['packets'])==1 and hexdump(j['packets'][0]['data'])==wire,'authored payload identity mismatch')
   return run([ff,'-v','error','-i',f,'-map','0:a:0','-c:a','pcm_s32le','-f','s32le','pipe:1'])
  for rate in (48000,96000):
   for ch in (1,2):
    minimum=4//ch
    for pat,n,blocks in [('minimal',minimum,1),('multi-block-noise',240,4),('extremes',120,3),('lane-pattern',32,2),('short-noise',minimum*7,3)]:
     r=random.Random(99264+rate+ch)
     count=n*blocks*ch
     if pat=='extremes':
      choices=[-524288,524287,-1,0,1,-127,127,15,16]
      vals=[choices[i%len(choices)] for i in range(count)]
     elif pat=='lane-pattern':vals=[(i//ch)*(1 if i%ch==0 else -1) for i in range(count)]
     else:vals=[r.randrange(-524288,524288) for _ in range(count)]
     pcm=b''.join(struct.pack('<i',v<<12) for v in vals)
     groups=[authored(vals[i:i+n*ch],rate,ch) for i in range(0,len(vals),n*ch)]
     wire=b''.join(groups);ref=b''.join(carrier(g,rate,ch) for g in groups)
     need(ref==pcm,'authored 20-bit oracle samples differ')
     enc=run([fm,'dvd-pcm-encode63',rate,ch,20,-3,n],pcm)
     need(enc==wire,'native encode differs from independent packing')
     # Cross-read actual native bytes by replacing the same VOB payload with
     # native output and decoding them using the external oracle.
     stride=len(groups[0]);cross=b''.join(carrier(enc[i:i+stride],rate,ch) for i in range(0,len(enc),stride))
     need(cross==pcm,'native 20-bit encoder cross-read mismatch')
     dec=run([fm,'dvd-pcm-decode63',rate,ch,20,-3,n],wire)
     need(dec==ref,'native 20-bit decoder mismatch')
     cases.append(dict(rate=rate,channels=ch,pattern=pat,frames=n,blocks=blocks,pcm_sha=sha(pcm),wire_sha=sha(wire),crossread_sha=sha(cross)))
    for label,mode,rr,cc,bb,pts,frames,data in [
     ('low-bit0','encode',rate,ch,20,0,n,bytes([pcm[0]|1])+pcm[1:]),
     ('low-bit8','encode',rate,ch,20,0,n,pcm[:1]+bytes([pcm[1]|1])+pcm[2:]),
     ('short-pcm','encode',rate,ch,20,0,n,pcm[:-1]),
     ('empty','encode',rate,ch,20,0,n,b''),
     ('pts-overflow','encode',rate,ch,20,2**63-1,n,pcm),
     ('unsupported-rate','encode',rate+1,ch,20,0,n,pcm),
     ('unsupported-ch','encode',rate,3,20,0,n,pcm),
     ('unsupported-width','encode',rate,ch,28,0,n,pcm),
     ('misaligned-frame-count','encode',rate,ch,20,0,1,bytes(ch*4)),
     ('frames-excess','encode',rate,ch,20,0,241,pcm),
     ('short-wire','decode',rate,ch,20,0,n,wire[:-1]),
     ('bad-header-width','decode',rate,ch,20,0,n,wire[:1]+bytes([wire[1]^0x80])+wire[2:]),
     ('bad-header-rate','decode',rate,ch,20,0,n,wire[:1]+bytes([wire[1]^0x10])+wire[2:]),
     ('bad-header-reserved','decode',rate,ch,20,0,n,wire[:2]+bytes([wire[2]|1])+wire[3:]),
     ('oversize','decode',rate,ch,20,0,n,bytes(256*1024+1))]:
     q=subprocess.run([fm,'dvd-pcm-'+mode+'63',str(rr),str(cc),str(bb),str(pts),str(frames)],input=data,capture_output=True,timeout=60)
     need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,ch,label])
 print(json.dumps(dict(profile='DVD LPCM 20-bit mono/stereo 48/96 kHz, S32LE high-aligned, native D/E and FFmpeg decode cross-read; FFmpeg encoder falls back to 24-bit, so no upstream encoder parity',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
