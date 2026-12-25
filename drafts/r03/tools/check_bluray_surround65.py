#!/usr/bin/env python3
"""Native full-block Blu-ray LPCM canonical surround D/E, exact M2TS reference packets."""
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
  f=Path(td)/'authored.m2ts'
  for rate in (48000,96000,192000):
   for ch,layout in [(3,"3.0"),(4,"4.0"),(5,"5.0(side)"),(6,"5.1(side)"),(7,"7.0"),(8,"7.1")]:
    for bits in (16,24):
     if ch==8 and bits==24:continue
     B=bits//8;n=B*120;fmt='s'+str(bits)+'le'
     for tag,blocks in [('single-block',1),('multi-block-noise',4),('extremes',3),('lane-pattern',2)]:
      r=random.Random(92062+rate+ch+bits);size=n*blocks*ch*B
      if tag=='extremes':
       vals=[-(1<<(bits-1)),(1<<(bits-1))-1,-1,0,1,-127,127]
       raw=b''.join(vals[i%len(vals)].to_bytes(B,'little',signed=True) for i in range(size//B))
      elif tag=='lane-pattern':
       raw=b''.join(((i//ch)*(1 if i%ch==0 else -1)).to_bytes(B,'little',signed=True) for i in range(size//B))
      else:raw=r.randbytes(size)
      run([ff,'-v','error','-y','-f',fmt,'-ar',rate,'-ac',ch,'-channel_layout',layout,'-i','pipe:0','-c:a','pcm_bluray','-mpegts_m2ts_mode','1','-f','mpegts',f],raw)
      j=json.loads(run([fp,'-v','error','-show_packets','-show_data','-show_streams','-of','json',f]))
      s=j['streams'][0];packets=[hexdump(x['data']) for x in j['packets']]
      need(s['codec_name']=='pcm_bluray' and int(s['sample_rate'])==rate and s['channels']==ch and s['channel_layout']==layout and int(s.get('bits_per_raw_sample',bits))==bits,'M2TS LPCM stream mismatch')
      need(len(packets)==blocks and all(len(w)==n*((ch+1)//2*2)*B+4 for w in packets),'reference block shape mismatch')
      wire=b''.join(packets)
      ref=run([ff,'-v','error','-i',f,'-map','0:a:0','-c:a','pcm_'+fmt,'-f',fmt,'pipe:1'])
      need(ref==raw,'oracle PCM not exact')
      enc=run([fm,'bluray-pcm-encode62',rate,ch,bits,-3],raw)
      need(enc==wire,'native encode differs from reference LPCM packet bytes')
      dec=run([fm,'bluray-pcm-decode62',rate,ch,bits,-3],wire)
      need(dec==ref,'native decode differs from reference PCM')
      cases.append(dict(rate=rate,channels=ch,bits=bits,pattern=tag,blocks=blocks,wire_sha=sha(wire),pcm_sha=sha(ref)))
     for label,mode,rr,cc,bb,pts,data in [
      ('short-pcm','encode',rate,ch,bits,0,raw[:-1]),('empty','encode',rate,ch,bits,0,b''),
      ('pts-overflow','encode',rate,ch,bits,2**63-1,raw),('bad-rate','encode',rate+1,ch,bits,0,raw),
      ('bad-ch','encode',rate,9,bits,0,raw),('bad-bits','encode',rate,ch,20,0,raw),
      ('short-wire','decode',rate,ch,bits,0,wire[:-1]),('header-size','decode',rate,ch,bits,0,bytes([wire[0]^1])+wire[1:]),
      ('header-rate','decode',rate,ch,bits,0,wire[:2]+bytes([wire[2]^1])+wire[3:]),
      ('header-reserved','decode',rate,ch,bits,0,wire[:3]+bytes([wire[3]|1])+wire[4:]),
      ('header-bits','decode',rate,ch,bits,0,wire[:3]+bytes([wire[3]^0x80])+wire[4:]),
      ('oversize','decode',rate,ch,bits,0,bytes(256*1024+1))]+(
         [('nonzero-odd-layout-pad','decode',rate,ch,bits,0,wire[:4+ch*B]+b'\1'+wire[5+ch*B:])] if ch%2 else []):
      q=subprocess.run([fm,'bluray-pcm-'+mode+'62',str(rr),str(cc),str(bb),str(pts)],input=data,capture_output=True,timeout=60)
      need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,ch,bits,label])
  for rate in (48000,96000,192000):
   for mode,data in [('encode',bytes(360*8*3)),('decode',bytes(360*8*3+4))]:
    q=subprocess.run([fm,'bluray-pcm-'+mode+'62',str(rate),'8','24','0'],input=data,capture_output=True,timeout=60)
    need(q.returncode!=0 and not q.stdout,'7.1 24-bit must remain unqualified');rejected.append([rate,8,24,'unqualified-'+mode])
 print(json.dumps(dict(profile='Blu-ray LPCM 3.0/4.0/5.0(side)/5.1(side)/7.0/7.1 canonical surround; 16-bit 240-frame and 24-bit 360-frame blocks, 7.1 24-bit excluded (oracle mismatch); 48/96/192kHz; no native M2TS mux/demux',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
