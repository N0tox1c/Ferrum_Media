#!/usr/bin/env python3
"""Authored bounded IMA DAT4 packet profile, FFmpeg9.1 explicit decoder override, not a container."""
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
    for pat,sizes in (('one-byte',[5*ch]),('all-nibbles',[260*ch]),('noise',[4096,4096,257*ch]),('edges',[4096,4096,19*ch])):
     r=random.Random(13790+rate+ch);wire=bytearray();zero=bytearray()
     for idx,size in enumerate(sizes):
      n=size//ch-4
      for lane in range(ch):
       head=bytes(r.randrange(256) for _ in range(4))
       if pat=='noise':payload=bytes(r.randrange(256) for _ in range(n))
       elif pat=='all-nibbles':payload=bytes((i+lane*137)%256 for i in range(n))
       elif pat=='edges':payload=bytes((0x77,0x88,0x07,0xf8,0x00,0xff)[(i+lane+idx)%6] for i in range(n))
       else:payload=bytes([0x01 if lane==0 else 0xfe])
       wire.extend(head+payload);zero.extend(bytes(4)+payload)
     f.write_bytes(wire);opts=['-f','u8','-sample_rate',rate,'-ch_layout',layout]
     j=json.loads(run([fp,'-v','error',*opts,'-show_packets','-show_streams','-show_data','-of','json',f]))
     info=j['streams'][0];need(info['codec_name']=='pcm_u8' and int(info['sample_rate'])==rate and info['channels']==ch and b''.join(hexdump(pkt['data']) for pkt in j['packets'])==wire,'raw oracle carrier mismatch')
     q=subprocess.run([ff,'-v','debug','-debug_ts',*map(str,opts),'-c:a','adpcm_ima_dat4','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'],capture_output=True,timeout=60)
     need(q.returncode==0 and b'adpcm_ima_dat4' in q.stderr,'actual DAT4 decoder not confirmed')
     ticks=[int(t) for t in re.findall(rb'demuxer ->[^\n]*? duration:(\d+)',q.stderr)]
     need(ticks==[(size//ch-4)*2 for size in sizes],f'actual reference decode packet layout {ticks=} {sizes=}')
     ref=q.stdout;need(len(ref)==sum((s-4*ch)*4 for s in sizes),'reference PCM extent')
     dec=run([fm,'dat4-decode45',rate,ch,-3,4096],wire)
     need(dec==ref,f'native decode mismatch {rate=} {pat=} {ch=}')
     # Change only the opaque four-byte prefixes: both decoders must emit
     # identical samples. The test claims no meaning for those bytes.
     f.write_bytes(zero)
     again=run([ff,'-v','error',*opts,'-c:a','adpcm_ima_dat4','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'])
     native=run([fm,'dat4-decode45',rate,ch,-3,4096],zero)
     need(again==native==ref,'opaque prefix changed decoded samples')
     cases.append(dict(rate=rate,channels=ch,pattern=pat,reference_packets=len(sizes),frames=len(ref)//(2*ch),scalar_samples=len(ref)//2,prefix_invariance=True,wire_sha=sha(wire),zero_prefix_wire_sha=sha(zero),pcm_sha=sha(dec)))
   bad=[('partial-stereo',rate,2,0,4096,bytes(9)),('header-only',rate,2,0,4096,bytes(8)),('wrong-channels',rate,3,0,4095,bytes(15)),('unsupported-rate',rate+1,1,0,4096,bytes(5)),('clock-overflow',rate,1,2**63-1,4096,bytes(5)),('packet-zero',rate,1,0,0,bytes(5)),('packet-oversized',rate,1,0,4097,bytes(5)),('fixture-oversized',rate,1,0,4096,bytes(65537)),('empty',rate,1,0,4096,b'')]
   for label,*v,data in bad:
    q=subprocess.run([fm,'dat4-decode45',*map(str,v)],input=data,capture_output=True,timeout=60)
    need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,label])
 print(json.dumps(dict(profile='DAT4 mono/stereo channel-major 4-byte opaque prefix, MSB-first persistent IMA state, no container',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
