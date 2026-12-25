#!/usr/bin/env python3
"""Authored bounded SBPro mono ADPCM 2/2.6/4-bit, explicit FFmpeg9.1 decoder override, not a container."""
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
  for rate_i,rate in enumerate((8000,16000,22050,32000,44100,48000)):
   for mode,step,packet_sizes in ((2,4,(128,256,512,512,1024,1024)),(3,3,(256,512,512,1024,1024,1024)),(4,2,(256,512,1024,1024,2048,2048))):
    packet_size=packet_sizes[rate_i]
    for pattern in ('anchor-low','anchor-high','byte-sweep','noise','saturate-recover'):
     r=random.Random(13790+rate+mode)
     if pattern=='anchor-low':wire=bytes([0])
     elif pattern=='anchor-high':wire=bytes([255,0,0,0,255])
     elif pattern=='byte-sweep':wire=bytes([37])+bytes(range(256))
     elif pattern=='noise':wire=r.randbytes(8449)
     else:
      up={2:0x55,3:0x6d,4:0x77}[mode]
      wire=bytes([128])+bytes([up]*128+[0]*16+[255]*128+[0]*16+[up,255,0,0x88]*64)*16
     f.write_bytes(wire);opts=['-f','u8','-sample_rate',rate,'-ch_layout','mono']
     j=json.loads(run([fp,'-v','error',*opts,'-show_packets','-show_streams','-show_data','-of','json',f]))
     info=j['streams'][0];need(info['codec_name']=='pcm_u8' and int(info['sample_rate'])==rate and info['channels']==1 and b''.join(hexdump(pkt['data']) for pkt in j['packets'])==wire,'raw oracle carrier mismatch')
     q=subprocess.run([ff,'-v','debug','-debug_ts',*map(str,opts),'-c:a',f'adpcm_sbpro_{mode}','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'],capture_output=True,timeout=60)
     need(q.returncode==0 and f'adpcm_sbpro_{mode}'.encode() in q.stderr,'actual SBPro decoder not confirmed')
     packets=len(re.findall(rb'demuxer ->[^\n]*? duration:',q.stderr));need(packets==(len(wire)+packet_size-1)//packet_size,'actual reference packet count')
     ref=q.stdout;need(len(ref)==2*(1+step*(len(wire)-1)),'reference PCM extent')
     for division in (packet_size,4096,1 if len(wire)<4096 else 257):
      dec=run([fm,'sbpro-decode47',mode,rate,1,-3,division],wire)
      need(dec==ref,f'native decode mismatch {rate=} {pattern=} {mode=} {division=}')
     cases.append(dict(rate=rate,mode=mode,pattern=pattern,reference_packets=packets,reference_packet_size=packet_size,native_partitions=3,scalar_samples=len(ref)//2,wire_sha=sha(wire),pcm_sha=sha(ref)))
    for label,v,data in [('wrong-channels',(mode,rate,2,0,4096),bytes(3)),('unsupported-rate',(mode,rate+1,1,0,4096),bytes(1)),('clock-overflow',(mode,rate,1,2**63-1,4096),bytes(1)),('packet-zero',(mode,rate,1,0,0),bytes(1)),('packet-oversized',(mode,rate,1,0,4097),bytes(1)),('fixture-oversized',(mode,rate,1,0,4096),bytes(65537)),('empty',(mode,rate,1,0,4096),b''),('wrong-mode',(5,rate,1,0,4096),bytes(1))]:
     q=subprocess.run([fm,'sbpro-decode47',*map(str,v)],input=data,capture_output=True,timeout=60)
     need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,mode,label])
 print(json.dumps(dict(profile='SBPro mono 2/2.6/4-bit, single literal anchor independent of subsequent zero-start predictor, persistent bounded state, no container',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
