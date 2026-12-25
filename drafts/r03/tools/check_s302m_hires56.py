#!/usr/bin/env python3
"""SMPTE 302M PCM stereo packed S24LE 48kHz, 20/24 bit exact wire and PCM."""
import argparse,random,tempfile,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump
def packet(bits,n,body):return struct.pack('>HH',n*((bits+4)//4),0x10 if bits==20 else 0x20)+body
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
  for bits in (20,24):
   unit=(bits+4)//4
   for n in (1,191,192,193,4095,4096,4097,6001,16384):
    for pat in ('zero','noise','ramp','edges'):
     r=random.Random(13790+n)
     if pat=='noise':values=[r.randrange(1<<bits) for _ in range(n*2)]
     elif pat=='ramp':values=[(i*137+(i%2)*12345)%(1<<bits) for i in range(n*2)]
     elif pat=='edges':values=[(0,(1<<bits)-1,1,(1<<(bits-1))-1,1<<(bits-1),2,(1<<bits)-2,0xabcde)[(i//22+i%2)%8] for i in range(n*2)]
     else:values=[0]*(n*2)
     pcm=b''.join((v<<(24-bits)).to_bytes(3,'little') for v in values)
     run([ff,'-v','error','-y','-f','s24le','-ar',48000,'-ac',2,'-i','pipe:0','-c:a','s302m','-bits_per_raw_sample',bits,'-strict','-2','-f','mpegts',f],pcm)
     j=json.loads(run([fp,'-v','error','-f','mpegts','-show_packets','-show_streams','-show_data','-of','json',f]))
     info=j['streams'][0];packets=[hexdump(pkt['data']) for pkt in j['packets']]
     need(info['codec_name']=='s302m' and int(info['sample_rate'])==48000 and info['channels']==2 and info['sample_fmt']=='s32' and int(info['bits_per_raw_sample'])==bits,'oracle profile mismatch')
     ref=b''.join(packets)
     need(len(packets)==(n+4095)//4096,'oracle packet division')
     got=run([fm,'s302m-hires-encode56',48000,2,bits,-7,4096],pcm)
     need(got==ref,f'native encoded mismatch {bits=} {n=} {pat=}')
     oracle=run([ff,'-v','error','-f','mpegts','-i',f,'-map','0:a:0','-c:a','pcm_s24le','-f','s24le','pipe:1'])
     need(oracle==pcm and run([fm,'s302m-hires-decode56',48000,2,bits,-7],ref)==oracle,'native/FF exact PCM mismatch')
     for division in (1 if n<=193 else 127,193):
      alt=run([fm,'s302m-hires-encode56',48000,2,bits,-7,division],pcm)
      need(run([fm,'s302m-hires-decode56',48000,2,bits,-7],alt)==pcm,'native subdivision mismatch')
     cases.append(dict(bits=bits,frames=n,pattern=pat,packets=len(packets),scalar_samples=n*2,wire_sha=sha(ref),pcm_sha=sha(pcm),alternate_partitions=2))
   good=packet(bits,1,bytes(unit))
   badD=[('bad-rate',48001,2,bits,0,good),('bad-channels',48000,1,bits,0,good),('wrong-bits',48000,2,16,0,good),('opposite-bits',48000,2,44-bits,0,good),('overflow',48000,2,bits,2**63-1,good),('empty',48000,2,bits,0,b''),('truncated',48000,2,bits,0,good[:-1]),('trailing',48000,2,bits,0,good+b'x'),('header-short',48000,2,bits,0,good[:3]),('header-reserved',48000,2,bits,0,good[:3]+bytes([good[3]|1])+good[4:]),('unsupported-channel',48000,2,bits,0,good[:2]+b'\x40'+good[3:]),('flags-a',48000,2,bits,0,good[:4+bits//8]+bytes([2 if bits==20 else 0x20])+good[5+bits//8:]),('flags-b',48000,2,bits,0,good[:-1]+b'\1'),('oversize',48000,2,bits,0,packet(bits,4097,bytes(4097*unit)))]
   badE=[('bad-rate',48001,2,bits,0,4096,bytes(6)),('bad-channels',48000,1,bits,0,4096,bytes(6)),('wrong-bits',48000,2,16,0,4096,bytes(6)),('overflow',48000,2,bits,2**63-1,4096,bytes(6)),('empty',48000,2,bits,0,4096,b''),('partial',48000,2,bits,0,4096,bytes(5)),('packet-zero',48000,2,bits,0,0,bytes(6)),('packet-oversize',48000,2,bits,0,4097,bytes(6)),('oversize',48000,2,bits,0,4096,bytes(262152)),('non-pcm',48000,2,bits,0,4096,b'\0\x72\xf8\0\x1f\x4e')]
   if bits==20:badE.append(('noncanonical-low-nibble',48000,2,bits,0,4096,b'\1'+bytes(5)))
   for mode,rows in [('decode',badD),('encode',badE)]:
    for label,*v,data in rows:
     q=subprocess.run([fm,'s302m-hires-'+mode+'56',*map(str,v)],input=data,capture_output=True,timeout=60)
     need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([bits,mode,label])
 print(json.dumps(dict(profile='SMPTE 302M stereo PCM-only packed S24LE 48kHz with explicit 20-bit left-aligned or full 24-bit precision, AES3 block markers, no container/non-PCM',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
