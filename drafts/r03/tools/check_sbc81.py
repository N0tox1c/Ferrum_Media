#!/usr/bin/env python3
"""SBC crossdecode and native encode quality, deterministic synthetic input."""
import argparse,random,json,subprocess,struct,math
from pathlib import Path
from check_wave06 import run,sha,need,hexdump
def samples(b):return struct.unpack('<'+'h'*(len(b)//2),b)
def metric(a,b):
 need(len(a)==len(b) and a,'unequal PCM extent')
 rms=math.sqrt(sum((x-y)**2 for x,y in zip(a,b))/len(a));mx=max(abs(x-y) for x,y in zip(a,b))
 need(mx<=6 and rms<=1.5,f'SBC crossdecode error max={mx} rms={rms}')
 return dict(rms=rms,max_abs=mx)
def source(rate,ch,pat):
 r=random.Random(13790+rate+ch)
 v=[r.randrange(-10000,10000) if pat=='noise' else (10000 if (i//ch)%120<60 else -10000) if pat=='pulse' else 0 for i in range(4096*ch)]
 return struct.pack('<'+'h'*len(v),*v)
def frames(w):
 out=[];off=0
 while off<len(w):
  h=w[off:off+4];need(len(h)==4 and h[0]==0x9c,'SBC header sync')
  mode=(h[1]>>2)&3;ch=1 if mode==0 else 2
  need((h[1]>>4)&3==3 and h[1]&1==1 and h[1]&2==0 and 2<=h[2]<=53 and mode!=1,'SBC frame profile')
  n=4+4*ch+(16*h[2]+(8 if mode==3 else 0)+7)//8
  need(off+n<=len(w),'SBC extent');out.append(w[off:off+n]);off+=n
 return out
def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 def oracle(w,rate,ch):
  j=json.loads(run([fp,'-v','error','-f','sbc','-show_packets','-show_streams','-show_data','-of','json','pipe:0'],w))
  need(b''.join(hexdump(p['data']) for p in j['packets'])==w,'reference packet identity')
  s=j['streams'][0];need(s['codec_name']=='sbc' and int(s['sample_rate'])==rate and s['channels']==ch,'reference stream format')
  return run([ff,'-v','error','-f','sbc','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],w)
 for rate in [16000,32000,44100,48000]:
  for ch in [1,2]:
   for pat in ['noise','pulse','silence']:
    raw=source(rate,ch,pat)
    for mult in ([4] if ch==1 else [3,6]):
     w=run([ff,'-v','error','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:0','-c:a','sbc','-b:a',rate*mult,'-f','sbc','pipe:1'],raw);pk=frames(w)
     ref=oracle(w,rate,ch);dec=run([fm,'sbc-decode81',rate,ch,-17],w)
     need(len(dec)==len(raw),'decoded frame count')
     cases.append(dict(direction='decode',rate=rate,channels=ch,pattern=pat,mode=(pk[0][1]>>2)&3,bitpool=pk[0][2],frames=len(pk),wire_sha=sha(w),reference_sha=sha(ref),pcm_sha=sha(dec),**metric(samples(ref),samples(dec))))
    w=run([fm,'sbc-encode81',rate,ch,-17],raw);pk=frames(w)
    need(w==run([fm,'sbc-encode81',rate,ch,0],raw),'encoder not deterministic')
    ref=oracle(w,rate,ch);native=run([fm,'sbc-decode81',rate,ch,0],w)
    need(len(ref)==len(raw),'crossread frame count')
    a0=samples(raw);a1=samples(ref);offset=73*ch;i0=256*ch;i1=len(a0)-128*ch
    x=a0[i0:i1];y=a1[i0+offset:i1+offset]
    rms=math.sqrt(sum((u-v)**2 for u,v in zip(x,y))/len(x))
    if pat=='silence':need(rms<=3,'encoded silence excessive noise');corr=None
    else:
     corr=sum(u*v for u,v in zip(x,y))/math.sqrt(sum(u*u for u in x)*sum(v*v for v in y))
     need(corr>=0.97 and rms<=1500,f'encoder quality {corr=} {rms=}')
    cases.append(dict(direction='encode',rate=rate,channels=ch,pattern=pat,mode=(pk[0][1]>>2)&3,bitpool=pk[0][2],frames=len(pk),wire_sha=sha(w),reference_sha=sha(ref),pcm_sha=sha(native),source_delay_frames=73,source_rms=rms,source_correlation=corr,**metric(samples(ref),samples(native))))
 raw=source(44100,1,'noise');w=run([fm,'sbc-encode81',44100,1,0],raw[:256]);badcrc=bytearray(w);badcrc[3]^=1
 badpool=bytearray(w);badpool[2]=1;badpool2=bytearray(w);badpool2[2]=54;badmode=bytearray(w);badmode[1]^=4;badblocks=bytearray(w);badblocks[1]&=0xcf;badsub=bytearray(w);badsub[1]^=1;badsync=bytearray(w);badsync[0]=0xad
 for label,act,rate,ch,pts,data in [('empty','decode',44100,1,0,b''),('truncated','decode',44100,1,0,w[:-1]),('bad-crc','decode',44100,1,0,bytes(badcrc)),('bad-crc-after-valid','decode',44100,1,0,w+bytes(badcrc)),('bitpool-low','decode',44100,1,0,bytes(badpool)),('bitpool-high','decode',44100,1,0,bytes(badpool2)),('mode','decode',44100,1,0,bytes(badmode)),('blocks','decode',44100,1,0,bytes(badblocks)),('subbands','decode',44100,1,0,bytes(badsub)),('sync','decode',44100,1,0,bytes(badsync)),('clock','decode',48000,1,0,w),('channels','decode',44100,2,0,w),('clock-overflow','decode',44100,1,2**63-2,w),('encoder-tail','encode',44100,1,0,raw[:255]),('encoder-empty','encode',44100,1,0,b''),('encoder-rate','encode',22050,1,0,raw[:256]),('encoder-channels','encode',44100,3,0,bytes(768)),('encoder-overflow','encode',44100,1,2**63-2,raw[:256])]:
  q=subprocess.run([fm,'sbc-'+act+'81',str(rate),str(ch),str(pts)],input=data,capture_output=True,timeout=60)
  need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='SBC 8 subbands/16 blocks, loudness bitpool2..53, mono/joint/stereo (nonjoint stereo >=32kHz), native encode mono32/joint53. Crossdecode tolerance not bit-exact. No mSBC/ABI certification.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
