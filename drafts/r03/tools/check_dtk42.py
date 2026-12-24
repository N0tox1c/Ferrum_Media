#!/usr/bin/env python3
"""Authored bounded DTK stereo ADPCM, explicit FFmpeg9.1 decoder override, not a container."""
import argparse,random,tempfile,json,subprocess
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
   for pat in ('noise','edges','impulse'):
    r=random.Random(13790+rate);wire=bytearray()
    for block in range(128):
     a1=(block%4)<<4|((block//4)%16);a2=((block+1)%4)<<4|((block//4+11)%16)
     wire.extend(bytes([a1,a2,a1,a2]))
     if pat=='noise':payload=bytes(r.randrange(256) for _ in range(28))
     elif pat=='edges':payload=bytes([0x77,0x88,0x07,0xf8,0x00,0xff,0x78]*4)
     else:payload=bytes([0x78])+bytes(27)
     wire.extend(payload)
    f.write_bytes(wire);opts=['-f','u8','-sample_rate',rate,'-ch_layout','stereo']
    j=json.loads(run([fp,'-v','error',*opts,'-show_packets','-show_streams','-show_data','-of','json',f]))
    info=j['streams'][0];need(info['codec_name']=='pcm_u8' and int(info['sample_rate'])==rate and info['channels']==2 and b''.join(hexdump(pkt['data']) for pkt in j['packets'])==wire,'raw oracle carrier mismatch')
    q=subprocess.run([ff,'-v','verbose',*map(str,opts),'-c:a','adpcm_dtk','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'],capture_output=True,timeout=60)
    need(q.returncode==0 and b'adpcm_dtk' in q.stderr,'actual DTK decoder not confirmed')
    ref=q.stdout;need(len(ref)==len(wire)//32*112,'reference PCM extent')
    for count in (1,7,64):
     dec=run([fm,'dtk-decode42',rate,2,-3,count],wire)
     need(dec==ref,f'native decode mismatch {rate=} {pat=} {count=}')
     cases.append(dict(rate=rate,pattern=pat,groups_per_packet=count,blocks=len(wire)//32,frames=len(wire)//32*28,scalar_samples=len(ref)//2,wire_sha=sha(wire),pcm_sha=sha(dec)))
   bad=[('partial-block',rate,2,0,1,bytes(31)),('wrong-channels',rate,1,0,1,bytes(32)),('unsupported-rate',rate+1,2,0,1,bytes(32)),('clock-overflow',rate,2,2**63-1,1,bytes(32)),('mismatched-copy',rate,2,0,1,bytes([0,0,1,0])+bytes(28)),('unknown-predictor',rate,2,0,1,bytes([0x40,0,0x40,0])+bytes(28)),('group-zero',rate,2,0,0,bytes(32)),('group-oversized',rate,2,0,65,bytes(32)),('fixture-oversized',rate,2,0,64,bytes(32*1025)),('empty',rate,2,0,1,b'')]
   for label,*v,data in bad:
    q=subprocess.run([fm,'dtk-decode42',*map(str,v)],input=data,capture_output=True,timeout=60)
    need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,label])
 print(json.dumps(dict(profile='DTK raw stereo canonical duplicate controls, 4 filters ×16 shifts, Q6 predictor, no container',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
