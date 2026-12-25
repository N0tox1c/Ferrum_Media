#!/usr/bin/env python3
"""DFPWM1a native mono U8, exact encoder and decoder across packet partitions."""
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
  f=Path(td)/'authored.dfpwm'
  for rate in (8000,16000,22050,32000,44100,48000):
   opts=['-f','dfpwm','-sample_rate',rate,'-ch_layout','mono']
   for pat,n in [('one',1),('all-byte',256),('noise',8192),('edges',4097),('long-run',8192)]:
    r=random.Random(13790+rate)
    if pat=='noise':payload=r.randbytes(n)
    elif pat=='all-byte':payload=bytes(i%256 for i in range(n))
    elif pat=='long-run':payload=bytes((0,255,255,0,85,170,127,128)[(i//1024)%8] for i in range(n))
    elif pat=='edges':payload=bytes((0,255,85,170,128,127,1,254)[i%8] for i in range(n))
    else:payload=b'\xa5'
    f.write_bytes(payload)
    j=json.loads(run([fp,'-v','error',*opts,'-show_packets','-show_streams','-show_data','-of','json',f]))
    info=j['streams'][0]
    need(info['codec_name']=='dfpwm' and int(info['sample_rate'])==rate and info['channels']==1 and b''.join(hexdump(pkt['data']) for pkt in j['packets'])==payload,'DFPWM reference packet identity mismatch')
    ref=run([ff,'-v','error',*opts,'-i',f,'-c:a','pcm_u8','-f','u8','pipe:1'])
    need(len(ref)==n*8,'reference PCM extent')
    for partition in (1 if n<=256 else 17,257,4096):
     got=run([fm,'dfpwm-decode54',rate,1,-7,partition],payload)
     need(got==ref,'DFPWM native decode mismatch')
    pcm=bytes((0,255,128,127,1,254,64,192)[i%8] for i in range(n*8)) if pat=='edges' else bytes((0,255,128,127,1,254,64,192)[i//8192%8] for i in range(n*8)) if pat=='long-run' else r.randbytes(n*8) if pat=='noise' else bytes(i%256 for i in range(n*8))
    # Whole 8-sample input units; use native U8 format rather than implicit S16 conversion.
    coded=run([ff,'-v','error','-f','u8','-ar',rate,'-ac',1,'-i','pipe:0','-c:a','dfpwm','-f','dfpwm','pipe:1'],pcm)
    need(len(coded)==n,'reference coded extent')
    for partition in (8 if n<=256 else 136,2056,32768):
     got=run([fm,'dfpwm-encode54',rate,1,-7,partition],pcm)
     need(got==coded,'DFPWM native encode mismatch')
    f.write_bytes(coded);cross=run([ff,'-v','error',*opts,'-i',f,'-c:a','pcm_u8','-f','u8','pipe:1'])
    need(len(cross)==n*8 and run([fm,'dfpwm-decode54',rate,1,-7,4096],coded)==cross,'DFPWM coded cross-read mismatch')
    cases.append(dict(rate=rate,pattern=pat,coded_bytes=n,samples=n*8,decode_partitions=3,encode_partitions=3,oracle_packets=len(j['packets']),decode_wire_sha=sha(payload),decoded_sha=sha(ref),encode_pcm_sha=sha(pcm),encoded_sha=sha(coded),cross_sha=sha(cross)))
   for mode,packet,good in [('decode',4096,b'x'),('encode',32768,bytes(8))]:
    bad=[('bad-rate',rate+1,1,0,packet,good),('bad-channels',rate,2,0,packet,good),('overflow',rate,1,2**63-1,packet,good),('empty',rate,1,0,packet,b''),('packet-zero',rate,1,0,0,good),('packet-oversize',rate,1,0,packet+8,good),('fixture-oversize',rate,1,0,packet,bytes(65544))]
    if mode=='encode':bad.extend([('PCM-partial',rate,1,0,packet,bytes(7)),('packet-partial',rate,1,0,7,good)])
    for label,rate2,ch,pts,part,data in bad:
     q=subprocess.run([fm,'dfpwm-'+mode+'54',str(rate2),str(ch),str(pts),str(part)],input=data,capture_output=True,timeout=60)
     need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,mode,label])
 print(json.dumps(dict(profile='DFPWM1a mono U8, fixed rates, 8 PCM samples/byte, exact independent decoder and encoder with persistent adaptive charge',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
