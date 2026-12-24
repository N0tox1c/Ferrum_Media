#!/usr/bin/env python3
"""Authored bounded EA XAS 4-bit ADPCM, explicit FFmpeg9.1 decoder override, not a container."""
import argparse,random,tempfile,json,subprocess,re,struct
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
    for pat in ('noise','edges','impulse'):
     r=random.Random(13790+rate+ch);wire=bytearray()
     for block in range(16):
      for lane in range(ch):
       for group in range(4):
        filt=(group+lane)%4;shift=(block+group*3+lane)%16
        if pat=='noise':x,y=r.randint(-2048,2047),r.randint(-2048,2047)
        elif pat=='edges':x,y=(-2048,2047) if (group+block+lane)%2 else (2047,-2048)
        else:x,y=(0,0) if group%2 else (16,-16)
        wire.extend(struct.pack('<HH',((x<<4)&0xffff)|filt,((y<<4)&0xffff)|shift))
       if pat=='noise':payload=bytes(r.randrange(256) for _ in range(60))
       elif pat=='edges':payload=bytes([0x77,0x88,0x07,0xf8,0x00,0xff]*10)
       else:payload=bytes([0x78])*4+bytes(56)
       wire.extend(payload)
     f.write_bytes(wire);opts=['-f','u8','-sample_rate',rate,'-ch_layout',layout]
     j=json.loads(run([fp,'-v','error',*opts,'-show_packets','-show_streams','-show_data','-of','json',f]))
     info=j['streams'][0];need(info['codec_name']=='pcm_u8' and int(info['sample_rate'])==rate and info['channels']==ch and b''.join(hexdump(pkt['data']) for pkt in j['packets'])==wire,'raw oracle carrier mismatch')
     q=subprocess.run([ff,'-v','debug','-debug_ts',*map(str,opts),'-c:a','adpcm_ea_xas','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'],capture_output=True,timeout=60)
     need(q.returncode==0 and b'adpcm_ea_xas' in q.stderr,'actual XAS decoder not confirmed')
     need(len(re.findall(rb'demuxer ->[^\n]*? duration:',q.stderr))==1,'actual reference packet count')
     ref=q.stdout;need(len(ref)==16*128*ch*2,'reference PCM extent')
     for count in (1,7,16):
      dec=run([fm,'xas-decode44',rate,ch,-3,count],wire)
      need(dec==ref,f'native decode mismatch {rate=} {pat=} {ch=} {count=}')
      cases.append(dict(rate=rate,channels=ch,pattern=pat,groups_per_packet=count,channel_blocks=16*ch,frames=16*128,scalar_samples=len(ref)//2,wire_sha=sha(wire),pcm_sha=sha(dec)))
   bad=[('partial-block',rate,1,0,1,bytes(75)),('partial-stereo',rate,2,0,1,bytes(76)),('wrong-channels',rate,3,0,1,bytes(228)),('unsupported-rate',rate+1,1,0,1,bytes(76)),('clock-overflow',rate,1,2**63-1,1,bytes(76)),('unknown-predictor',rate,1,0,1,bytes([4])+bytes(75)),('group-zero',rate,1,0,0,bytes(76)),('group-oversized',rate,2,0,27,bytes(152)),('fixture-oversized',rate,1,0,1,bytes(76*863)),('empty',rate,1,0,1,b'')]
   for label,*v,data in bad:
    q=subprocess.run([fm,'xas-decode44',*map(str,v)],input=data,capture_output=True,timeout=60)
    need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,label])
 print(json.dumps(dict(profile='EA XAS canonical mono/stereo independently anchored 76-byte channel blocks, 4 filters ×16 shifts, no container',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
