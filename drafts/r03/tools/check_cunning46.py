#!/usr/bin/env python3
"""Authored bounded CUNNING 4-bit ADPCM, explicit FFmpeg9.1 decoder override, not a container."""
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
    for pat,sizes in (('one-byte',[ch]),('all-nibbles',[256*ch]),('noise',[4096,4096,257*ch]),('edges',[4096,4096,19*ch]),('terminal-cooldown',[512*ch])):
     r=random.Random(13790+rate+ch);wire=bytearray()
     for idx,size in enumerate(sizes):
      n=size//ch
      for lane in range(ch):
       if pat=='noise':payload=bytes(r.randrange(256) for _ in range(n))
       elif pat=='all-nibbles':payload=bytes((i+lane*137)%256 for i in range(n))
       elif pat=='edges':payload=bytes((0x77,0x88,0x00,0xff,0x07,0xf8)[(i+lane+idx)%6] for i in range(n))
       elif pat=='terminal-cooldown':
        # Drive terminal index repeatedly, spend one signed residual at
        # zero-step, then sweep every lower index with explicit zero codes.
        codes=[7 if lane==0 else 9]*100+[15,15]+[0]*80+[9 if lane==0 else 7]*100+[1,1]+[0]*80
        for mag in (4,5,6,7):
         codes+=[mag]*64+[15,1]+[0]*64
        codes=(codes*((2*n+len(codes)-1)//len(codes)))[:2*n]
        payload=bytes(a|(b<<4) for a,b in zip(codes[::2],codes[1::2]))
       else:payload=bytes([0x01 if lane==0 else 0xfe])
       wire.extend(payload)
     f.write_bytes(wire);opts=['-f','u8','-sample_rate',rate,'-ch_layout',layout]
     j=json.loads(run([fp,'-v','error',*opts,'-show_packets','-show_streams','-show_data','-of','json',f]))
     info=j['streams'][0];need(info['codec_name']=='pcm_u8' and int(info['sample_rate'])==rate and info['channels']==ch and b''.join(hexdump(pkt['data']) for pkt in j['packets'])==wire,'raw oracle carrier mismatch')
     q=subprocess.run([ff,'-v','debug','-debug_ts',*map(str,opts),'-c:a','adpcm_ima_cunning','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'],capture_output=True,timeout=60)
     need(q.returncode==0 and b'adpcm_ima_cunning' in q.stderr,'actual CUNNING decoder not confirmed')
     need(len(re.findall(rb'demuxer ->[^\n]*? duration:',q.stderr))==len(sizes),'actual reference packet count')
     ref=q.stdout;need(len(ref)==len(wire)*4,'reference PCM extent')
     dec=run([fm,'cunning-decode46',rate,ch,-3,4096],wire)
     need(dec==ref,f'native decode mismatch {rate=} {pat=} {ch=}')
     cases.append(dict(rate=rate,channels=ch,pattern=pat,reference_packets=len(sizes),frames=len(ref)//(2*ch),scalar_samples=len(ref)//2,wire_sha=sha(wire),pcm_sha=sha(dec)))
   bad=[('partial-stereo',rate,2,0,4096,bytes(3)),('wrong-channels',rate,3,0,4095,bytes(6)),('unsupported-rate',rate+1,1,0,4096,bytes(1)),('clock-overflow',rate,1,2**63-1,4096,bytes(1)),('packet-zero',rate,1,0,0,bytes(1)),('packet-oversized',rate,1,0,4097,bytes(1)),('fixture-oversized',rate,1,0,4096,bytes(65537)),('empty',rate,1,0,4096,b'')]
   for label,*v,data in bad:
    q=subprocess.run([fm,'cunning-decode46',*map(str,v)],input=data,capture_output=True,timeout=60)
    need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,label])
 print(json.dumps(dict(profile='CUNNING mono/stereo planar 4-bit signed residual, geometric scale and observed terminal zero step, no container',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
