#!/usr/bin/env python3
"""Named standard SBC matrix: exact 4/8 bands, 4/8/12/16 blocks, all four modes, both allocations."""
import argparse,random,json,subprocess,struct,math,itertools,concurrent.futures
from pathlib import Path
from check_wave06 import run,sha,need,hexdump
from check_sbc81 import samples,metric

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 modes={'mono':0,'dual':1,'stereo':2,'joint':3};cases=[];rejected=[]
 def source(rate,ch,pat):
  r=random.Random(13790+rate+ch);v=[r.randrange(-10000,10000) if pat=='noise' else (10000 if (i//ch)%120<60 else -10000) if pat=='pulse' else 0 for i in range(3840*ch)]
  return struct.pack('<'+'h'*len(v),*v)
 def expected(rate,mode,alloc,bands,blocks):
  ch=1 if mode=='mono' else 2;pool=(32 if mode in ('mono','dual') else 53) if bands==4 else (40 if mode in ('mono','dual') else 80)
  h=((16000,32000,44100,48000).index(rate)<<6)|((blocks//4-1)<<4)|(modes[mode]<<2)|(2 if alloc=='snr' else 0)|(1 if bands==8 else 0)
  n=4+(4*bands*ch)//8+(blocks*pool*(ch if mode in ('mono','dual') else 1)+(bands if mode=='joint' else 0)+7)//8
  return ch,pool,h,n,f'sbc-{mode}-{alloc}-b{blocks}-s{bands}'
 def oracle(w,rate,ch,probe):
  if probe:
   j=json.loads(run([fp,'-v','error','-f','sbc','-show_packets','-show_streams','-show_data','-of','json','pipe:0'],w));need(b''.join(hexdump(p['data']) for p in j['packets'])==w,'reference packet identity');s=j['streams'][0];need(s['codec_name']=='sbc' and int(s['sample_rate'])==rate and s['channels']==ch,'reference stream format')
  return run([ff,'-v','error','-f','sbc','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],w)
 def framecheck(w,rate,mode,alloc,bands,blocks):
  ch,pool,h,n,name=expected(rate,mode,alloc,bands,blocks);need(len(w)==3840//(bands*blocks)*n,'frame extent')
  need(all(w[i:i+3]==bytes((0x9c,h,pool)) for i in range(0,len(w),n)),'named wire header');return ch,pool,n,name
 def verify(item):
  rate,mode,alloc,bands,blocks=item;ch,pool,h,n,name=expected(*item);result=[];noise_wire=None
  for pat in ('noise','pulse','silence'):
   raw=source(rate,ch,pat);w=run([fm,'sbc-encode82',rate,ch,name,-17],raw);framecheck(w,*item)
   if pat=='noise':
    noise_wire=w;need(w==run([fm,'sbc-encode82',rate,ch,name,0],raw),'encoder not deterministic')
   ref=oracle(w,rate,ch,pat=='noise');native=run([fm,'sbc-decode82',rate,ch,name,-17],w);need(len(ref)==len(raw)==len(native),'PCM count')
   # Fixed analysis/synthesis filterbank delay: 9*subbands+1 samples,
   # no lag fitting. The same guard as Wave81, with 4-band delay 37.
   x,y=samples(raw),samples(ref);offset=(9*bands+1)*ch;i0=256*ch;i1=len(x)-128*ch;u=x[i0:i1];v=y[i0+offset:i1+offset];rms=math.sqrt(sum((i-j)**2 for i,j in zip(u,v))/len(u));corr=None
   if pat=='silence':need(rms<=3,'encoded silence excessive noise')
   else:
    corr=sum(i*j for i,j in zip(u,v))/math.sqrt(sum(i*i for i in u)*sum(j*j for j in v));need(corr>=0.97 and rms<=1500,f'encoder quality {item} {pat} {corr=} {rms=}')
   result.append(dict(direction='native_encode_crossdecode',rate=rate,channels=ch,mode=mode,allocation=alloc,blocks=blocks,subbands=bands,bitpool=pool,pattern=pat,frames=len(w)//n,wire_sha=sha(w),reference_sha=sha(ref),pcm_sha=sha(native),source_delay_frames=9*bands+1,source_rms=rms,source_correlation=corr,**metric(samples(ref),samples(native))))
  return item,result,noise_wire
 jobs=[x for x in itertools.product((16000,32000,44100,48000),('mono','dual','stereo','joint'),('loud','snr'),(4,8),(4,8,12,16)) if x not in ((16000,'joint','loud',8,12),(16000,'joint','loud',8,16))];wires={}
 with concurrent.futures.ThreadPoolExecutor(max_workers=4) as ex:
  for item,res,wire in ex.map(verify,jobs):cases.extend(res);wires[item]=wire
 # Every named profile rejects a valid, independently encoded sibling
 # differing only in allocation, not just a corrupt CRC or length.
 def reject(args,data,label):
  q=subprocess.run([str(x) for x in args],input=data,capture_output=True,timeout=60);need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);return label
 def wrong(item):
  rate,mode,alloc,bands,blocks=item;ch,pool,h,n,name=expected(*item);sibling=(rate,mode,'snr' if alloc=='loud' else 'loud',bands,blocks)
  if sibling not in wires:sibling=(rate,'stereo',alloc,bands,blocks)
  return reject([fm,'sbc-decode82',rate,ch,name,0],wires[sibling],f'{rate}-{name}-valid-wrong-profile')
 with concurrent.futures.ThreadPoolExecutor(max_workers=4) as ex:rejected.extend(ex.map(wrong,jobs))
 # Foreign FFmpeg encoder does produce these exact five standard profiles.
 # Only these are qualified as foreign same-profile D; remaining matrix
 # D uses independently cross-read native-generated wires.
 for rate,mode,bitrate in [(r,'mono',round(r*5.5)) for r in (16000,32000,44100,48000)]+[(32000,'stereo',344000)]:
  ch,pool,h,n,name=expected(rate,mode,'loud',8,16);raw=source(rate,ch,'noise');w=run([ff,'-v','error','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:0','-c:a','sbc','-b:a',bitrate,'-f','sbc','pipe:1'],raw);framecheck(w,rate,mode,'loud',8,16);ref=oracle(w,rate,ch,True);native=run([fm,'sbc-decode82',rate,ch,name,0],w);cases.append(dict(direction='foreign_decode',rate=rate,channels=ch,mode=mode,allocation='loud',subbands=8,blocks=16,bitpool=pool,frames=len(w)//n,wire_sha=sha(w),reference_sha=sha(ref),pcm_sha=sha(native),**metric(samples(ref),samples(native))))
 item=(44100,'dual','snr',4,4);ch,pool,h,n,name=expected(*item);w=wires[item];one=w[:n];raw=source(44100,ch,'noise')[:4*4*ch*2];d=[fm,'sbc-decode82',44100,ch,name,0];e=[fm,'sbc-encode82',44100,ch,name,0];crc=bytearray(one);crc[3]^=1;sync=bytearray(one);sync[0]=0xad
 for label,cmd,data in [('empty-decode',d,b''),('truncated',d,one[:-1]),('crc',d,bytes(crc)),('late-crc',d,one+bytes(crc)),('msbc-sync',d,bytes(sync)),('wrong-clock',[fm,'sbc-decode82',48000,ch,name,0],one),('wrong-channels',[fm,'sbc-decode82',44100,1,name,0],one),('legacy-default',[fm,'sbc-decode81',44100,ch,0],one),('decode-overflow',[fm,'sbc-decode82',44100,ch,name,2**63-2],one),('encode-tail',e,raw[:-1]),('encode-empty',e,b''),('encode-overflow',[fm,'sbc-encode82',44100,ch,name,2**63-2],raw),('invalid-profile',[fm,'sbc-encode82',44100,ch,'sbc-dual-snr-b5-s4',0],raw),('invalid-rate',[fm,'sbc-encode82',22050,ch,name,0],raw)]:rejected.append(reject(cmd,data,label))
 for blocks in (12,16):
  name=f'sbc-joint-loud-b{blocks}-s8';raw=source(16000,2,'pulse');rejected.append(reject([fm,'sbc-encode82',16000,2,name,0],raw,f'unsupported-16000-joint-loud-b{blocks}-s8'))
 print(json.dumps(dict(profile='Named standard SBC 254 exact rate/mode/allocation/geometry configurations; fixed bitpools 32/53 (4 subbands), 40/80 (8 subbands), native E/D independently cross-read plus five actual foreign D; excludes 16kHz joint loudness 8-band 12/16-block (pulse RMS >1.5). No mSBC or arbitrary bitpool claim.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected)))
if __name__=='__main__':main()
