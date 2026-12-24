#!/usr/bin/env python3
"""Authored bounded AFC stereo 4-bit ADPCM, independent FFmpeg 9.1 decode oracle."""
import argparse,random,struct,tempfile,json,subprocess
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
  f=Path(td)/'authored.afc'
  for rate in (8000,16000,22050,32000,44100,48000):
   for pat in ('noise','impulse'):
    r=random.Random(13790+rate);wire=bytearray()
    for control in range(256):
     for lane in (0,1):
      h=(control+lane*43)%256
      data=bytes(r.randrange(256) for _ in range(8)) if pat=='noise' else bytes([0x70 if lane==0 else 0x80])+bytes(7)
      wire.extend(bytes([h])+data)
    n=len(wire)//18*16;header=struct.pack('>IIH',len(wire),n,rate)+bytes(22);f.write_bytes(header+wire)
    j=json.loads(run([fp,'-v','error','-f','afc','-show_packets','-show_streams','-show_data','-of','json',f]))
    info=j['streams'][0];need(info['codec_name']=='adpcm_afc' and int(info['sample_rate'])==rate and info['channels']==2 and info['channel_layout']=='stereo' and hexdump(info['extradata'])==bytes([16]),'AFC fixture stream mismatch')
    seq=b''.join(hexdump(pkt['data']) for pkt in j['packets']);need(seq==wire and sum(int(pkt['duration']) for pkt in j['packets'])==n,'reference packet extent/timing')
    ref=run([ff,'-v','error','-f','afc','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1']);need(len(ref)==n*4,'reference PCM extent')
    for count in (1,7,64):
     dec=run([fm,'afc-decode40',rate,2,-3,count,16],wire)
     need(dec==ref,f'native decode mismatch {rate=} {pat=} {count=}')
     cases.append(dict(rate=rate,pattern=pat,groups_per_packet=count,frames=n,blocks=len(wire)//9,reference_packets=len(j['packets']),scalar_samples=n*2,wire_sha=sha(wire),pcm_sha=sha(dec)))
   bad=[('truncated',rate,2,0,1,16,bytes(17)),('wrong-channels',rate,1,0,1,16,bytes(18)),('unsupported-rate',rate+1,2,0,1,16,bytes(18)),('clock-overflow',rate,2,2**63-1,1,16,bytes(18)),('wrong-extradata',rate,2,0,1,4,bytes(18)),('group-zero',rate,2,0,0,16,bytes(18)),('group-oversized',rate,2,0,65,16,bytes(18)),('fixture-oversized',rate,2,0,64,16,bytes(18*1025))]
   for label,*v,data in bad:
    q=subprocess.run([fm,'afc-decode40',*map(str,v)],input=data,capture_output=True,timeout=60)
    need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,label])
 print(json.dumps(dict(profile='AFC stereo 0x10 extra, raw 9-byte four-bit channel blocks, all coefficient-shift controls',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
