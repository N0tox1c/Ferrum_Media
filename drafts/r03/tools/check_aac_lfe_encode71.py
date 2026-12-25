#!/usr/bin/env python3
"""AAC-LC 5.1-back/7.1 long-window LFE spectral cap, FFmpeg9.1 oracle."""
import argparse,json,math,random,struct,subprocess
from pathlib import Path
from check_aac_encode10 import sha,need,run,metric
p=argparse.ArgumentParser(description=__doc__)
for n in ('candidate','ffmpeg','ffprobe'):
 p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
for n,t in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]:
 need(sha(t.read_bytes())==getattr(a,n+'_sha'),'binary pin mismatch')
 if n!='candidate':need(run([t,'-version']).startswith((n+' version 9.1 ').encode()),'wrong oracle version')
# LOAS/LATM supports the full four-bit ASC configuration 12 (7.1);
# an ADTS header's 3-bit configuration cannot represent it.
def latm(asc,raw):
 b='0'+'0'+'1'+'000000'+'0000'+'000'+f'{int.from_bytes(asc,"big"):016b}'+'000'+'11111111'+'0'+'0'
 n=len(raw);b+='11111111'*(n//255)+f'{n%255:08b}'+''.join(f'{v:08b}' for v in raw)
 b+='0'*(-len(b)%8);payload=int(b,2).to_bytes(len(b)//8,'big');n=len(payload)
 need(0<n<8192,'LOAS extent')
 return bytes([0x56,0xe0|(n>>8),n&255])+payload
def parse(data,rate,ch,origin,n):
 cfg=12 if ch==8 else ch;idx=(96000,88200,64000,48000,44100,32000,24000,22050,16000,12000,11025,8000,7350).index(rate)
 asc=((2<<11)|(idx<<7)|(cfg<<3)).to_bytes(2,'big')
 need(data[:6]==b'\0\0\0\x02'+asc,'ASC')
 pos=6;pk=[]
 while pos<len(data):
  need(pos+16<=len(data),'record extent')
  t,d,size=struct.unpack_from('>qII',data,pos);pos+=16
  need(t==origin-1024+1024*len(pk) and d==1024,'packet clock')
  need(0<size<=768*ch and pos+size<=len(data),'packet extent')
  pk.append(data[pos:pos+size]);pos+=size
 need(len(pk)==n+1,'priming/tail count')
 return asc,pk
cases=[];rejected=[]
for rate in (96000,88200,64000,24000,22050,16000,12000,11025,8000,7350):
 for ch,layout in [(6,'5.1'),(8,'7.1')]:
  for mode in ('tones','gated','noise','coherent','lfe-stopband'):
   n=12;origin=-93;rng=random.Random(70000+rate+ch)
   pcm=[]
   for i in range(n*1024):
    shared=.22*math.sin(2*math.pi*523*i/rate)
    # Continuous smooth raised-cosine guard at both input ends; permits
    # a stringent passband comparison, including overlap and drain.
    fade=min(i, n*1024-1-i, 2048)/2048
    for c in range(ch):
     if c==3:
      v=(.22*math.sin(2*math.pi*(1000 if mode=='lfe-stopband' else 43)*i/rate))*(.5-.5*math.cos(math.pi*fade))
     elif mode=='noise':v=(rng.random()-.5)*.24
     else:v=.22*math.sin(2*math.pi*(337+c*211)*i/rate)+.09*math.sin(2*math.pi*(997+c*173)*i/rate)
     if c!=3 and mode=='gated' and 2048<=i<3072:v=0.
     if c!=3 and mode=='coherent':v=shared+.04*v
     pcm.append(v)
   raw=struct.pack('<'+'f'*len(pcm),*pcm)
   args=[fm,'aac-lfe-indexed-encode',rate,ch,origin]
   coded=run(args,raw);asc,pk=parse(coded,rate,ch,origin,n)
   # 5.1 uses ADTS independently; cfg12 needs LOAS.
   if ch==6:
    idx=(96000,88200,64000,48000,44100,32000,24000,22050,16000,12000,11025,8000,7350).index(rate);wire=b''
    for q in pk:
     length=len(q)+7
     wire+=bytes([0xff,0xf1,(1<<6)|(idx<<2)|(ch>>2),((ch&3)<<6)|(length>>11),(length>>3)&255,((length&7)<<5)|0x1f,0xfc])+q
    fmt='aac'
   else:wire=b''.join(latm(asc,q) for q in pk);fmt='loas'
   st=json.loads(run([fp,'-v','error','-f',fmt,'-i','-','-show_streams','-of','json'],wire))['streams'][0]
   need(st['codec_name']==('aac' if ch==6 else 'aac_latm') and st['profile']=='LC' and st['sample_rate']==str(rate) and st['channels']==ch and st['channel_layout']==layout,f'ffprobe layout/profile {st}')
   ref=run([ff,'-v','error','-f',fmt,'-i','-','-c:a','pcm_f32le','-f','f32le','-'],wire)
   native=run([fm,'audio-sequence-decode','aac',rate,ch],coded)
   need(len(ref)==len(native)==(n+1)*1024*ch*4,'coded samples')
   r=struct.unpack('<'+'f'*(len(ref)//4),ref);v=struct.unpack('<'+'f'*(len(native)//4),native)
   scores=[]
   for c in range(ch):
    def lane(x):return struct.pack('<'+'f'*len(x[c::ch]),*x[c::ch])
    quality=metric(lane(pcm),lane(r[1024*ch:]));cross=metric(lane(r),lane(v))
    if mode=='lfe-stopband' and c==3:
     es=sum(z*z for z in pcm[c::ch]);eo=sum(z*z for z in r[(1024*ch+c)::ch])
     rejection=10*math.log10(es/max(eo,1e-30));need(rejection>=45,f'LFE 1kHz stopband attenuation {rejection}')
     quality=dict(stopband_attenuation_db=rejection)
    else:
     need(quality['snr_db']>=22 and quality['peak_abs']<=.12,f'{rate}:{ch}:{mode}:lane{c} source quality {quality}')
    need(cross['snr_db']>=75 and cross['peak_abs']<=.001,f'{rate}:{ch}:{mode}:lane{c} cross {cross}')
    scores.append(dict(quality=quality,crossread=cross))
   cases.append(dict(rate=rate,channels=ch,mode=mode,coded_packets=len(pk),coded_bytes=sum(map(len,pk)),lanes=scores,sha256=sha(coded)))
   if mode=='noise':
    bad=[('partial',args,raw[:-4]),('nan',args,struct.pack('<f',float('nan'))+raw[4:]),('range',args,struct.pack('<f',1.125)+raw[4:]),('old-default',[fm,'aac-sequence-encode',rate,ch,origin],raw),('old-surround',[fm,'aac-surround-sequence-encode',rate,ch,origin],raw),('old-lfe',[fm,'aac-lfe-sequence-encode',rate,ch,origin],raw),('invalid-rate',[fm,'aac-lfe-indexed-encode',16001,ch,origin],raw),('invalid-channel',[fm,'aac-lfe-indexed-encode',rate,7,origin],raw)]
    for name,cmd,b in bad:
     q=subprocess.run(list(map(str,cmd)),input=b,capture_output=True,timeout=60);need(q.returncode and not q.stdout,name);rejected.append([rate,ch,name])
# Independently walk actual silent SCE/CPE syntax until the LFE tag.
# With zero SFBs the preceding elements contain no section/scalefactor/
# spectral fields, so no codec-internal instrumentation is needed.
for rate in (96000,88200,64000,24000,22050,16000,12000,11025,8000,7350):
 for ch in (6,8):
  n=8;origin=-93;pcm=[]
  for i in range(n*1024):
   fade=min(i,n*1024-1-i,2048)/2048
   for c in range(ch):pcm.append(.22*math.sin(2*math.pi*43*i/rate)*(.5-.5*math.cos(math.pi*fade)) if c==3 else 0.)
  raw=struct.pack('<'+'f'*len(pcm),*pcm);coded=run([fm,'aac-lfe-indexed-encode',rate,ch,origin],raw);asc,pk=parse(coded,rate,ch,origin,n)
  bands=[]
  for q in pk:
   b=''.join(f'{v:08b}' for v in q);pos=0
   def read(k):
    global pos
    v=int(b[pos:pos+k],2);pos+=k;return v
   def info():
    need(read(4)==0,'long sine-window syntax');v=read(6);need(read(1)==0,'predictor absent');return v
   need(read(3)==0 and read(4)==0,'center SCE tag');read(8);need(info()==0 and read(3)==0,'silent SCE')
   for tag in range(2 if ch==6 else 3):
    need(read(3)==1 and read(4)==tag and read(1)==1,'CPE order/tag/common window')
    need(info()==0 and read(2)==0,'silent CPE common info')
    for _ in range(2):read(8);need(read(3)==0,'silent ICS flags')
   need(read(3)==3 and read(4)==0,'actual LFE id/tag');read(8);sfb=info();need(sfb<=2,'actual LFE max_sfb cap');bands.append(sfb)
  need(any(bands),'LFE nonempty spectral exercise')
  ref=run([ff,'-v','error','-f','loas','-i','-','-c:a','pcm_f32le','-f','f32le','-'],b''.join(latm(asc,q) for q in pk))
  native=run([fm,'audio-sequence-decode','aac',rate,ch],coded)
  need(len(ref)==len(native)==(n+1)*1024*ch*4,'controlled coded duration')
  r=struct.unpack('<'+'f'*(len(ref)//4),ref);v=struct.unpack('<'+'f'*(len(native)//4),native)
  def lane(x,c):return struct.pack('<'+'f'*len(x[c::ch]),*x[c::ch])
  for c in range(ch):
   if c!=3:need(all(z==0 for z in r[c::ch]) and all(z==0 for z in v[c::ch]),'silent channel leakage')
  quality=metric(lane(pcm,3),lane(r[1024*ch:],3));cross=metric(lane(r,3),lane(v,3))
  need(quality['snr_db']>=22 and quality['peak_abs']<=.12 and cross['snr_db']>=75 and cross['peak_abs']<=.001,'controlled LFE PCM quality')
  cases.append(dict(rate=rate,channels=ch,mode='controlled-lfe-element',max_sfb=bands,quality=quality,crossread=cross,sha256=sha(coded)))
print(json.dumps(dict(profile='AAC LC additional 10 indexed rates 7.35–96kHz 5.1-back and 7.1 config12 native no-PNS long-window encoder, 256–480kbps/ch except 64kbps LFE capped at two SFBs and <=120Hz MDCT bin centers',cases=cases,rejected=rejected,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha)))
