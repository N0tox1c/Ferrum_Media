#!/usr/bin/env python3
"""Authored locked DV audio-only DIF packets; ITU-R BT.1618, FFmpeg9.1 oracle."""
import argparse,random,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def fixture(half,count,pat,r):
 b=bytearray(2*half*9*80)
 for seq in range(2*half):
  for row in range(9):
   i=(seq*9+row)*80
   b[i:i+8]=bytes([0x76,seq<<4|7,row])+b'\xff'*5
   if pat=='noise':payload=r.randbytes(72)
   elif pat=='marker':payload=struct.pack('>36H',*((i//2+j)%65536 for j in range(36)))
   elif pat=='extrema':payload=struct.pack('>36h',*([-32768,-1,0,1,32767,16384]*6))
   elif pat=='isolate':payload=bytes(72) if seq>=half else r.randbytes(72)
   else:payload=bytes(72)
   b[i+8:i+80]=payload
  i=(seq*9+(3 if seq%2==0 else 0))*80
  b[i+3:i+8]=bytes([0x50,0x40|count,0x10|int(seq>=half),0xc0|(0x20 if half==6 else 0),0xc0])
  b[i+83:i+88]=bytes([0x51,0x3c,0xcf,0xa0,0xff])
 return bytes(b)

def wave(half,raw):
 tag=0x215 if half==5 else 0x216
 align=2*half*9*80
 fmt=struct.pack('<HHIIHHH',tag,2,48000,192000,align,16,0)
 body=b'WAVEfmt '+struct.pack('<I',len(fmt))+fmt+b'data'+struct.pack('<I',len(raw))+raw
 return b'RIFF'+struct.pack('<I',len(body))+body

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 for half,name in [(5,'dv-ntsc-locked16'),(6,'dv-pal-locked16')]:
  for pattern in ['noise','marker','extrema','isolate','silence']:
   for counts in ([20],[22],[20,22,22,20,22]) if half==5 else ([24],[24]*4):
    rng=random.Random(13790+half+len(counts))
    frames=[fixture(half,c,pattern,rng) for c in counts];raw=b''.join(frames)
    f=wave(half,raw)
    j=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_data','-of','json','pipe:0'],f));s=j['streams'][0]
    need(s['codec_name']=='dvaudio' and int(s['sample_rate'])==48000 and s['channels']==2,'oracle codec identity')
    need(b''.join(hexdump(pkt['data']) for pkt in j['packets'])==raw,'oracle demux packet identity')
    ref=run([ff,'-v','error','-xerror','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],f)
    n=sum((1580+c if half==5 else 1920) for c in counts)
    need(len(ref)==n*4,'reference PCM extent')
    dec=run([fm,'dvaudio-decode83',name,-17],raw)
    need(dec==ref,'DV sample mismatch')
    cases.append(dict(profile=name,pattern=pattern,frames=len(counts),samples_per_channel=n,scalar_samples=n*2,reference_packets=len(j['packets']),wire_sha=sha(raw),pcm_sha=sha(ref)))
 name='dv-ntsc-locked16';b=fixture(5,20,'marker',random.Random(1));bad=[]
 for label,offset,value in [('DIF-section',0,0),('DIF-sequence',1,0x17),('DIF-index',2,1),('source-pack',243,0),('locked-count',244,0x55),('channel-mode',245,0x1f),('system',246,0xe0),('nonlinear-mode',247,0xc1),('rate',247,0xc8),('control-pack',323,0),('emphasis',324,0x3d),('fade',325,0xdf),('reverse',326,0x20),('second-lane-source',5*720+3,0)]:
  z=bytearray(b);z[offset]=value;bad.append((label,name,0,bytes(z)))
 bad.extend([('empty',name,0,b''),('truncated',name,0,b[:-1]),('trailing',name,0,b+b'x'),('wrong-profile','dv-pal-locked16',0,b),('unknown-profile','wrong',0,b),('overflow',name,2**63-2,b),('oversize',name,0,bytes(256*1024+1))])
 for label,profile,t,data in bad:
  res=subprocess.run([fm,'dvaudio-decode83',profile,str(t)],input=data,capture_output=True,timeout=60)
  need(res.returncode!=0 and not res.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='Ulead DV audio-only DIF 48k stereo 16-bit locked 1600/1602 NTSC or 1920 PAL. No nonlinear PCM/other rates/whole DV demux/auxiliary interpretation.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
