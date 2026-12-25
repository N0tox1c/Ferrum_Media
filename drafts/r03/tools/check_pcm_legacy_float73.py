#!/usr/bin/env python3
"""Independent legacy Cool Edit float PCM normalization; authored WAV oracle."""
import argparse,random,json,subprocess,struct,math
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def wave(rate,ch,bits,pcm):
 fmt=struct.pack('<HHIIHHHH',1,ch,rate,rate*4*ch,4*ch,bits,2,1)
 body=b'WAVEfmt '+struct.pack('<I',len(fmt))+fmt+b'data'+struct.pack('<I',len(pcm))+pcm
 return b'RIFF'+struct.pack('<I',len(body))+body

def source(n,ch,pat,scale,seed):
 r=random.Random(seed)
 if pat=='levels':
  values=[0.,-0.,1.,-1.,scale,-scale,scale/2,-scale/2,2*scale,-2*scale,3.14159265,-0.21234]
  return struct.pack('<'+'f'*len(values)*ch,*(values*ch))
 if pat=='bits':
  edges=[0,0x80000000,1,2,3,7,0x007fffff,0x00800000,0x00800001,0x3f800000,0xbf800000,0x7f7fffff,0xff7fffff,0x80000001,0x807fffff,0x80800000]
  return struct.pack('<'+'I'*len(edges)*ch,*(edges*ch))
 if pat=='one':return struct.pack('<'+'f'*ch,*([-scale] if ch==1 else [-scale,scale]))
 patterns=[]
 for i in range(n*ch):
  if pat=='spectrum':
   exponent=i%255
   patterns.append((r.randrange(2)<<31)|(exponent<<23)|r.randrange(1<<23))
  else:
   v=r.randrange(1<<32)
   if (v>>23)&255==255:v^=1<<23
   patterns.append(v)
 return struct.pack('<'+'I'*len(patterns),*patterns)

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 for codec,bits,scale in [('pcm_f16le',32,32768),('pcm_f24le',24,8388608)]:
  for rate in [22050,44100,48000,96000]:
   for ch in [1,2]:
    for pat,n in [('one',1),('levels',12),('bits',16),('spectrum',255),('full-packet',1024//ch)]:
     raw=source(n,ch,pat,scale,rate+ch+n)
     f=wave(rate,ch,bits,raw)
     j=json.loads(run([fp,'-v','error','-show_streams','-show_packets','-show_data','-of','json','pipe:0'],f))
     s=j['streams'][0]
     need(s['codec_name']==codec and int(s['sample_rate'])==rate and s['channels']==ch,'actual legacy WAV reference stream mismatch')
     need(b''.join(hexdump(pkt['data']) for pkt in j['packets'])==raw,'reference packet identity')
     ref=run([ff,'-v','error','-i','pipe:0','-c:a','pcm_f32le','-f','f32le','pipe:1'],f)
     gold=b''.join(struct.pack('<f',x/scale) for (x,) in struct.iter_unpack('<f',raw))
     dec=run([fm,'decode',codec,rate,ch],raw)
     need(dec==ref==gold and len(dec)==len(raw),f'legacy normalization mismatch {codec=} {rate=} {ch=} {pat=}')
     cases.append(dict(codec=codec,rate=rate,channels=ch,pattern=pat,samples=len(raw)//4,wire_sha=sha(raw),pcm_sha=sha(ref)))
  for label,act,rate,ch,wire in [('empty','decode',22050,1,b''),('truncated','decode',22050,1,b'123'),('partial-stereo','decode',22050,2,bytes(4)),('oversize','decode',22050,1,bytes(4100)),('unsupported-rate','decode',32000,1,bytes(4)),('channels','decode',22050,3,bytes(12)),('encoder','encode',22050,1,bytes(4)),('nan','decode',22050,1,struct.pack('<I',0x7fc00000)),('signaling-nan','decode',22050,1,struct.pack('<I',0x7f800001)),('infinity','decode',22050,1,struct.pack('<f',math.inf)),('negative-infinity','decode',22050,1,struct.pack('<f',-math.inf))]:
   q=subprocess.run([fm,act,codec,str(rate),str(ch)],input=wire,capture_output=True,timeout=60)
   need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);rejected.append([codec,label])
 print(json.dumps(dict(profile='Cool Edit legacy 16.8/24.0 unnormalized finite IEEE float32 PCM decoder mono/stereo; genuine authored WAV crossread, no demux/encoder claim',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
