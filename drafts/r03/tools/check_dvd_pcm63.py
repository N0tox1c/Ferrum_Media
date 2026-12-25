#!/usr/bin/env python3
"""Native packet DVD LPCM D/E; independently authored single-packet VOB reference."""
import argparse,random,json,subprocess,tempfile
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
 with tempfile.TemporaryDirectory() as td:
  f=Path(td)/'authored.vob'
  for rate in (48000,96000):
   for ch in (1,2):
    for bits in (16,24):
     B=bits//8;fmt='s'+str(bits)+'le';min_n=1 if bits==16 else 4//ch
     for tag,n,blocks in [('minimal',min_n,1),('multi-block-noise',240,4),('extremes',120,3),('lane-pattern',32,2),('short-noise',min_n*7,3)]:
      r=random.Random(92063+rate+ch+bits);size=n*blocks*ch*B;stride=n*ch*B
      if tag=='extremes':
       vals=[-(1<<(bits-1)),(1<<(bits-1))-1,-1,0,1,-127,127]
       raw=b''.join(vals[i%len(vals)].to_bytes(B,'little',signed=True) for i in range(size//B))
      elif tag=='lane-pattern':
       raw=b''.join(((i//ch)*(1 if i%ch==0 else -1)).to_bytes(B,'little',signed=True) for i in range(size//B))
      else:raw=r.randbytes(size)
      ref=b'';wire=b''
      for start in range(0,len(raw),stride):
       block=raw[start:start+stride]
       run([ff,'-v','error','-y','-f',fmt,'-ar',rate,'-ac',ch,'-i','pipe:0','-c:a','pcm_dvd','-f','vob',f],block)
       j=json.loads(run([fp,'-v','error','-select_streams','a','-show_packets','-show_data','-show_streams','-of','json',f]))
       s=j['streams'][0];packets=[hexdump(x['data']) for x in j['packets']]
       need(s['codec_name']=='pcm_dvd' and int(s['sample_rate'])==rate and s['channels']==ch and int(s.get('bits_per_raw_sample',bits))==bits,'VOB LPCM stream mismatch')
       need(len(packets)==1 and len(packets[0])==stride+3,'reference block shape mismatch')
       wire+=packets[0]
       ref+=run([ff,'-v','error','-i',f,'-map','0:a:0','-c:a','pcm_'+fmt,'-f',fmt,'pipe:1'])
      need(ref==raw,'oracle PCM not exact')
      enc=run([fm,'dvd-pcm-encode63',rate,ch,bits,-3,n],raw)
      need(enc==wire,f'native encode differs {rate=} {ch=} {bits=} {tag=} {n=} first native={enc[:24].hex()} ref={wire[:24].hex()}')
      dec=run([fm,'dvd-pcm-decode63',rate,ch,bits,-3,n],wire)
      need(dec==ref,'native decode differs from reference PCM')
      cases.append(dict(rate=rate,channels=ch,bits=bits,pattern=tag,frames_per_packet=n,blocks=blocks,wire_sha=sha(wire),pcm_sha=sha(ref)))
     for label,mode,rr,cc,bb,pts,frames,data in [
      ('short-pcm','encode',rate,ch,bits,0,n,raw[:-1]),('empty','encode',rate,ch,bits,0,n,b''),
      ('pts-overflow','encode',rate,ch,bits,2**63-1,n,raw),('bad-rate','encode',rate+1,ch,bits,0,n,raw),
      ('bad-ch','encode',rate,3,bits,0,n,raw),('bad-bits','encode',rate,ch,28,0,n,raw),
      ('short-wire','decode',rate,ch,bits,0,n,wire[:-1]),('header-number','decode',rate,ch,bits,0,n,bytes([wire[0]^1])+wire[1:]),
      ('header-rate','decode',rate,ch,bits,0,n,wire[:1]+bytes([wire[1]^0x10])+wire[2:]),
      ('header-reserved','decode',rate,ch,bits,0,n,wire[:2]+bytes([wire[2]|1])+wire[3:]),
      ('header-bits','decode',rate,ch,bits,0,n,wire[:1]+bytes([wire[1]^0x80])+wire[2:]),
      ('oversize','decode',rate,ch,bits,0,n,bytes(256*1024+1)),
      ('frames-zero','encode',rate,ch,bits,0,0,raw),('frames-excess','encode',rate,ch,bits,0,241,raw)]+(
         [('misaligned-24bit','encode',rate,ch,bits,0,1,bytes(ch*B))] if bits==24 else []):
      q=subprocess.run([fm,'dvd-pcm-'+mode+'63',str(rr),str(cc),str(bb),str(pts),str(frames)],input=data,capture_output=True,timeout=60)
      need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,ch,bits,label])
 print(json.dumps(dict(profile='DVD LPCM mono/stereo 16 and 24-bit packets <=240 frames, aligned 4-scalar 24-bit groups; 48/96kHz; canonical 0c/80 header only; no native VOB mux/demux',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
