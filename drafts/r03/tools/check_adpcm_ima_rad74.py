#!/usr/bin/env python3
"""Authored RSD4RADP packets, actual demuxed FFmpeg9.1 oracle and lane checks."""
import argparse,random,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def block(ch,pat,j,r):
 if pat=='anchor':indexes=[0]*ch; samples=[1234,-2345][:ch]
 elif pat=='sweep':indexes=[0,88][:ch] if j%2==0 else [88,0][:ch];samples=[0]*ch
 elif pat=='clipping':indexes=[88]*ch;samples=[32760,-32760][:ch]
 elif pat=='index':indexes=[j%89,(88-j)%89][:ch];samples=[(-1 if c else 1)*(j*171%32768) for c in range(ch)]
 else:indexes=[r.randrange(89) for _ in range(ch)];samples=[r.randint(-32768,32767) for _ in range(ch)]
 b=b''.join(struct.pack('<hh',a,p) for a,p in zip(indexes,samples))
 if pat=='anchor':return b+bytes(16*ch)
 if pat=='sweep':return b+bytes((j*16+i)%256 for i in range(16*ch))
 if pat=='clipping':return b+bytes([0x77 if c==0 else 0xff for i in range(16) for c in range(ch)])
 if pat=='isolation':return b+bytes([0 if c==1 else i*11%256 for i in range(16) for c in range(ch)])
 return b+r.randbytes(16*ch)

def rsd(rate,ch,wire):
 h=b'RSD4RADP'+struct.pack('<III',ch,16,rate)
 return h+bytes(2048-len(h))+wire

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 for rate in [22050,24000,32000,44100,48000]:
  for ch in [1,2]:
   for pat,n in [('anchor',1),('sweep',16),('noise',19),('clipping',7),('index',89),('isolation',8),('bound',4096//(20*ch))]:
    r=random.Random(13790+rate+ch+n)
    blocks=[block(ch,pat,j,r) for j in range(n)];raw=b''.join(blocks)
    f=rsd(rate,ch,raw)
    j=json.loads(run([fp,'-v','error','-f','rsd','-show_packets','-show_streams','-show_data','-of','json','pipe:0'],f))
    s=j['streams'][0]
    need(s['codec_name']=='adpcm_ima_rad' and int(s['sample_rate'])==rate and s['channels']==ch,'actual RSD decoder identity')
    need(b''.join(hexdump(pkt['data']) for pkt in j['packets'])==raw,'reference demux packet identity')
    ref=run([ff,'-v','error','-f','rsd','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],f)
    need(len(ref)==n*32*ch*2,'reference PCM extent')
    for division in (n,1,min(n,7)):
     pieces=[b''.join(blocks[i:i+division]) for i in range(0,n,division)]
     wire=b''.join(struct.pack('<H',len(x))+x for x in pieces)
     dec=run([fm,'radp-decode74',rate,ch,-17],wire)
     need(dec==ref,f'native RADP mismatch {rate=} {pat=} {ch=} {division=}')
    cases.append(dict(rate=rate,channels=ch,pattern=pat,blocks=n,reference_packets=len(j['packets']),native_partitions=3,scalar_samples=len(ref)//2,wire_sha=sha(raw),pcm_sha=sha(ref)))
 def pack(b):return struct.pack('<H',len(b))+b
 valid=bytes(20)
 bad=[('empty',24000,1,0,b''),('truncated-prefix',24000,1,0,b'\0'),('truncated-packet',24000,1,0,b'\x08\0abc'),('empty-packet',24000,1,0,pack(b'')),('partial-block',24000,1,0,pack(bytes(19))),('partial-stereo',24000,2,0,pack(bytes(20))),('oversize-packet',24000,1,0,pack(bytes(4100))),('index-high',24000,1,0,pack(b'\x59\0'+bytes(18))),('index-negative',24000,1,0,pack(b'\xff\xff'+bytes(18))),('invalid-second-lane',24000,2,0,pack(bytes(4)+b'\x59\0'+bytes(34))),('unsupported-channel',24000,3,0,pack(bytes(60))),('unsupported-clock',8000,1,0,pack(valid)),('clock-overflow',24000,1,2**63-2,pack(valid)),('oversized-fixture',24000,1,0,bytes(65537)),('bad-trailing-packet',24000,1,0,pack(valid)+b'\0')]
 for label,rate,ch,pts,wire in bad:
  q=subprocess.run([fm,'radp-decode74',str(rate),str(ch),str(pts)],input=wire,capture_output=True,timeout=60)
  need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='Radical RADP independent 20-byte/channel ADPCM blocks, 32 frames/block, mono/stereo 22.05/24/32/44.1/48kHz; no RSD demux/encoder',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
