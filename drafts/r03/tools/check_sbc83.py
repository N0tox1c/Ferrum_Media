#!/usr/bin/env python3
"""Lower-rate 4-band standard SBC matrix, 16/32 bitpool, 4/8/12/16 blocks, all modes/allocations."""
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
  ch=1 if mode=='mono' else 2;pool=16 if mode in ('mono','dual') else 32
  h=((16000,32000,44100,48000).index(rate)<<6)|((blocks//4-1)<<4)|(modes[mode]<<2)|(2 if alloc=='snr' else 0)|(1 if bands==8 else 0)
  n=4+(4*bands*ch)//8+(blocks*pool*(ch if mode in ('mono','dual') else 1)+(bands if mode=='joint' else 0)+7)//8
  return ch,pool,h,n,f'sbc-{mode}-{alloc}-b{blocks}-s{bands}-p{pool}'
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
 jobs=list(itertools.product((16000,32000,44100,48000),('mono','dual','stereo','joint'),('loud','snr'),(4,),(4,8,12,16)));wires={}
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
 # Foreign same-profile D optionally admitted below; native generated
 # streams are independently cross-read for every configured profile.
 foreign_profiles=[(16000,'mono',4,112000,.001),(16000,'stereo',4,192000,.001),(32000,'mono',4,224000,.001),(32000,'mono',12,160000,.003),(32000,'stereo',4,384000,.001),(32000,'stereo',12,298667,.003),(32000,'stereo',16,288000,.004),(44100,'mono',4,308700,.001),(44100,'mono',12,220500,.002),(44100,'mono',16,209475,.003),(44100,'stereo',12,411600,.002),(44100,'stereo',16,396900,.003),(48000,'mono',4,336000,.001),(48000,'mono',12,240000,.002),(48000,'mono',16,228000,.003),(48000,'joint',12,448000,.002),(48000,'joint',16,432000,.003)]
 for rate,mode,blocks,bitrate,delay in foreign_profiles:
  ch,pool,h,n,name=expected(rate,mode,'loud',4,blocks);raw=source(rate,ch,'noise');w=run([ff,'-v','error','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:0','-c:a','sbc','-sbc_delay',delay,'-b:a',bitrate,'-f','sbc','pipe:1'],raw);framecheck(w,rate,mode,'loud',4,blocks);ref=oracle(w,rate,ch,True);native=run([fm,'sbc-decode82',rate,ch,name,0],w);cases.append(dict(direction='foreign_decode',rate=rate,channels=ch,mode=mode,allocation='loud',subbands=4,blocks=blocks,bitpool=pool,frames=len(w)//n,wire_sha=sha(w),reference_sha=sha(ref),pcm_sha=sha(native),**metric(samples(ref),samples(native))))
 item=(44100,'dual','snr',4,4);ch,pool,h,n,name=expected(*item);w=wires[item];one=w[:n];raw=source(44100,ch,'noise')[:4*4*ch*2];d=[fm,'sbc-decode82',44100,ch,name,0];e=[fm,'sbc-encode82',44100,ch,name,0];crc=bytearray(one);crc[3]^=1;sync=bytearray(one);sync[0]=0xad
 for label,cmd,data in [('empty-decode',d,b''),('truncated',d,one[:-1]),('crc',d,bytes(crc)),('late-crc',d,one+bytes(crc)),('msbc-sync',d,bytes(sync)),('wrong-clock',[fm,'sbc-decode82',48000,ch,name,0],one),('wrong-channels',[fm,'sbc-decode82',44100,1,name,0],one),('legacy-default',[fm,'sbc-decode81',44100,ch,0],one),('decode-overflow',[fm,'sbc-decode82',44100,ch,name,2**63-2],one),('encode-tail',e,raw[:-1]),('encode-empty',e,b''),('encode-overflow',[fm,'sbc-encode82',44100,ch,name,2**63-2],raw),('invalid-profile',[fm,'sbc-encode82',44100,ch,'sbc-dual-snr-b5-s4',0],raw),('invalid-rate',[fm,'sbc-encode82',22050,ch,name,0],raw)]:rejected.append(reject(cmd,data,label))
 for invalid in ('sbc-dual-snr-b4-s4-p15','sbc-dual-snr-b4-s8-p16','sbc-dual-snr-b4-s4-p32'):
  rejected.append(reject([fm,'sbc-encode82',44100,2,invalid,0],raw,invalid))
 print(json.dumps(dict(profile='Lower bitrate standard SBC 128 named 4-band configs, mode/alloc/block count exact, 16 mono/dual or 32 stereo/joint bitpool. Native E/D independently cross-read plus 17 actual foreign D.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected)))
if __name__=='__main__':main()
