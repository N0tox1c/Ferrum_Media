#!/usr/bin/env python3
"""SMPTE 302M PCM stereo S16LE 48 kHz exact native packet decode/encode."""
import argparse,random,tempfile,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump
def packet(n,body):return struct.pack('>HH',n*5,0)+body
def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 with tempfile.TemporaryDirectory() as td:
  f=Path(td)/'authored.ts'
  for n in (1,191,192,193,4095,4096,4097,6001,16384):
   for pat in ('zero','noise','ramp','edges'):
    r=random.Random(13790+n)
    if pat=='noise':pcm=r.randbytes(n*4)
    elif pat=='ramp':pcm=b''.join(struct.pack('<h',((i*137+(i%2)*12345)&65535)-32768) for i in range(n*2))
    elif pat=='edges':pcm=b''.join(struct.pack('<h',(-32768,32767,0,-1,1,-32767,32766,-16000)[(i//22+i%2)%8]) for i in range(n*2))
    else:pcm=bytes(n*4)
    run([ff,'-v','error','-y','-f','s16le','-ar',48000,'-ac',2,'-i','pipe:0','-c:a','s302m','-strict','-2','-f','mpegts',f],pcm)
    j=json.loads(run([fp,'-v','error','-f','mpegts','-show_packets','-show_streams','-show_data','-of','json',f]))
    info=j['streams'][0];packets=[hexdump(pkt['data']) for pkt in j['packets']]
    need(info['codec_name']=='s302m' and int(info['sample_rate'])==48000 and info['channels']==2 and info['sample_fmt']=='s16','oracle profile mismatch')
    ref=b''.join(packets)
    need(len(packets)==(n+4095)//4096,'oracle packet division')
    got=run([fm,'s302m-encode55',48000,2,-7,4096],pcm)
    need(got==ref,'native encoded packet mismatch')
    oracle=run([ff,'-v','error','-f','mpegts','-i',f,'-map','0:a:0','-c:a','pcm_s16le','-f','s16le','pipe:1'])
    need(oracle==pcm and run([fm,'s302m-decode55',48000,2,-7],ref)==oracle,'native/FF exact PCM mismatch')
    for division in (1 if n<=193 else 127,193):
     alt=run([fm,'s302m-encode55',48000,2,-7,division],pcm)
     need(run([fm,'s302m-decode55',48000,2,-7],alt)==pcm,'native subdivision mismatch')
    cases.append(dict(frames=n,pattern=pat,packets=len(packets),scalar_samples=n*2,wire_sha=sha(ref),pcm_sha=sha(pcm),alternate_partitions=2))
   # End profiles.
  good=packet(1,b'\0\0\x10\0\0')
  badD=[('bad-rate',48001,2,0,good),('bad-channels',48000,1,0,good),('overflow',48000,2,2**63-1,good),('empty',48000,2,0,b''),('truncated',48000,2,0,good[:-1]),('trailing',48000,2,0,good+b'x'),('header-short',48000,2,0,good[:3]),('header-reserved',48000,2,0,good[:2]+b'\0\x01'+good[4:]),('unsupported-channel',48000,2,0,good[:2]+b'\x40\0'+good[4:]),('unsupported-bits',48000,2,0,good[:2]+b'\0\x10'+good[4:]),('flags-a',48000,2,0,good[:6]+b'\x20'+good[7:]),('flags-b',48000,2,0,good[:-1]+b'\1'),('oversize',48000,2,0,packet(4097,bytes(4097*5))),('non-pcm',48000,2,0,packet(1,bytes([0x4e,0x1f,0x1f,0x87,0x20])))]
  badE=[('bad-rate',48001,2,0,4096,bytes(4)),('bad-channels',48000,1,0,4096,bytes(4)),('overflow',48000,2,2**63-1,4096,bytes(4)),('empty',48000,2,0,4096,b''),('partial',48000,2,0,4096,bytes(3)),('packet-zero',48000,2,0,0,bytes(4)),('packet-oversize',48000,2,0,4097,bytes(4)),('oversize',48000,2,0,4096,bytes(262148)),('non-pcm',48000,2,0,4096,b'\x72\xf8\x1f\x4e')]
  for mode,rows in [('decode',badD),('encode',badE)]:
   for label,*v,data in rows:
    q=subprocess.run([fm,'s302m-'+mode+'55',*map(str,v)],input=data,capture_output=True,timeout=60)
    need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([mode,label])
 print(json.dumps(dict(profile='SMPTE 302M stereo PCM-only S16LE 48kHz, 5 bytes per pair, AES3 block markers, no container/non-PCM',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
