#!/usr/bin/env python3
"""Authored bounded EA MAXIS XA 4-bit ADPCM, explicit FFmpeg9.1 decoder override, not a container."""
import argparse,random,tempfile,json,subprocess,re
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
  f=Path(td)/'authored.u8'
  for rate in (8000,16000,22050,32000,44100,48000):
   for ch in (1,2):
    layout='mono' if ch==1 else 'stereo'
    for mode in ('minimal','mixed-tail',0,1,2,3):
     r=random.Random(13790+rate+ch);wire=bytearray();sizes=[]
     if mode=='minimal':parts=[2*ch];controls=[(3,15)]
     elif mode=='mixed-tail':parts=[4096,4096,257*ch];controls=[(1,0),(2,5),(3,12)]
     else:parts=[4096]*16;controls=[(mode,s) for s in range(16)]
     for i,(size,(filt,shift)) in enumerate(zip(parts,controls)):
      h=bytes([filt<<4|shift]+([((filt+1)%4)<<4|((shift+7)%16)] if ch==2 else []))
      n=size-ch;sizes.append(size)
      if i%3==0:payload=bytes(r.randrange(256) for _ in range(n))
      elif i%3==1:payload=(bytes([0x77,0x88,0x00,0xff,0x07,0xf8])*((n+5)//6))[:n]
      else:payload=bytes([0x78])*ch+bytes(n-ch)
      wire.extend(h+payload)
     f.write_bytes(wire);opts=['-f','u8','-sample_rate',rate,'-ch_layout',layout]
     j=json.loads(run([fp,'-v','error',*opts,'-show_packets','-show_streams','-show_data','-of','json',f]))
     info=j['streams'][0];need(info['codec_name']=='pcm_u8' and int(info['sample_rate'])==rate and info['channels']==ch and b''.join(hexdump(pkt['data']) for pkt in j['packets'])==wire,'raw oracle carrier mismatch')
     q=subprocess.run([ff,'-v','debug','-debug_ts',*map(str,opts),'-c:a','adpcm_ea_maxis_xa','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'],capture_output=True,timeout=60)
     need(q.returncode==0 and b'adpcm_ea_maxis_xa' in q.stderr,'actual MAXIS XA decoder not confirmed')
     need(len(re.findall(rb'demuxer ->[^\n]*? duration:',q.stderr))==len(parts),'actual reference packet count')
     ref=q.stdout;need(len(ref)==sum((s-ch)*4 for s in sizes),'reference PCM extent')
     dec=run([fm,'maxis-xa-decode43',rate,ch,-3,4096],wire)
     need(dec==ref,f'native decode mismatch {rate=} {mode=} {ch=}')
     cases.append(dict(rate=rate,channels=ch,mode=mode,reference_packets=len(parts),frames=len(ref)//(2*ch),scalar_samples=len(ref)//2,wire_sha=sha(wire),pcm_sha=sha(dec)))
   bad=[('partial-stereo',rate,2,0,4096,bytes(3)),('header-only',rate,2,0,4096,bytes(2)),('wrong-channels',rate,3,0,4095,bytes(6)),('unsupported-rate',rate+1,1,0,4096,bytes(2)),('clock-overflow',rate,1,2**63-1,4096,bytes(2)),('unknown-predictor',rate,1,0,4096,bytes([0x40,0])),('packet-zero',rate,1,0,0,bytes(2)),('packet-oversized',rate,1,0,4097,bytes(2)),('fixture-oversized',rate,1,0,4096,bytes(65537)),('empty',rate,1,0,4096,b'')]
   for label,*v,data in bad:
    q=subprocess.run([fm,'maxis-xa-decode43',*map(str,v)],input=data,capture_output=True,timeout=60)
    need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,label])
 print(json.dumps(dict(profile='EA MAXIS XA canonical mono/stereo 4 filters ×16 shifts, high nibble first byte groups; no container',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
