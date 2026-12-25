#!/usr/bin/env python3
"""Authored bounded Zork 8-bit ADPCM, explicit FFmpeg9.1 decoder override, not a container."""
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
    for pat,n in [('one',1),('byte-sweep',256),('noise',8448//ch),('edges',4191),('scale-cooldown',1536)]:
     r=random.Random(13790+rate+ch)
     if pat=='noise':planes=[r.randbytes(n) for _ in range(ch)]
     elif pat=='byte-sweep':planes=[bytes((i+lane*137)%256 for i in range(n)) for lane in range(ch)]
     elif pat=='edges':planes=[bytes((0x7f,0xff,0x00,0x80,0x40,0xc0,0x3f,0xbf)[(i+lane)%8] for i in range(n)) for lane in range(ch)]
     elif pat=='scale-cooldown':
      seq=[127]*50+[0]*88+[255]*50+[128]*88
      for magnitude in range(128):seq += [127]*8+[magnitude]*8+[0]*8
      planes=[bytes((seq[i%len(seq)]+lane*128)%256 for i in range(n)) for lane in range(ch)]
     else:planes=[bytes([0x7f if lane==0 else 0xff]) for lane in range(ch)]
     wire=bytes(v for s in zip(*planes) for v in s)
     f.write_bytes(wire);opts=['-f','u8','-sample_rate',rate,'-ch_layout',layout]
     j=json.loads(run([fp,'-v','error',*opts,'-show_packets','-show_streams','-show_data','-of','json',f]))
     info=j['streams'][0];need(info['codec_name']=='pcm_u8' and int(info['sample_rate'])==rate and info['channels']==ch and b''.join(hexdump(pkt['data']) for pkt in j['packets'])==wire,'raw oracle carrier mismatch')
     q=subprocess.run([ff,'-v','debug','-debug_ts',*map(str,opts),'-c:a','adpcm_zork','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'],capture_output=True,timeout=60)
     need(q.returncode==0 and b'adpcm_zork' in q.stderr,'actual Zork decoder not confirmed')
     packets=len(re.findall(rb'demuxer ->[^\n]*? duration:',q.stderr));need(packets==(len(wire)+4095)//4096,'actual reference packet count')
     ref=q.stdout;need(len(ref)==len(wire)*2,'reference PCM extent')
     for division in (4096,257*ch,ch if n<=256 else 17*ch):
      dec=run([fm,'zork-decode50',rate,ch,-3,division],wire)
      need(dec==ref,f'native decode mismatch {rate=} {pat=} {ch=} {division=}')
     cases.append(dict(rate=rate,channels=ch,pattern=pat,reference_packets=packets,native_partitions=3,scalar_samples=len(ref)//2,wire_sha=sha(wire),pcm_sha=sha(ref)))
   bad=[('partial-stereo',rate,2,0,4096,bytes(3)),('wrong-channels',rate,3,0,4095,bytes(6)),('unsupported-rate',rate+1,1,0,4096,bytes(1)),('clock-overflow',rate,1,2**63-1,4096,bytes(1)),('packet-zero',rate,1,0,0,bytes(1)),('packet-oversized',rate,1,0,4097,bytes(1)),('fixture-oversized',rate,1,0,4096,bytes(65537)),('empty',rate,1,0,4096,b'')]
   for label,*v,data in bad:
    q=subprocess.run([fm,'zork-decode50',*map(str,v)],input=data,capture_output=True,timeout=60)
    need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,label])
 print(json.dumps(dict(profile='Zork mono/stereo interleaved 8-bit signed magnitude and weighted truncated bit deltas, persistent predictor/index, no container/encoder',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
