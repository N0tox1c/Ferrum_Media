#!/usr/bin/env python3
"""AAC-LC 48kHz named 3.0/5.0(back)/5.1(back) foreign D; explicit no PNS."""
import argparse,json,math,struct,random,subprocess
from pathlib import Path
from check_aac_encode10 import sha,need,run,metric
p=argparse.ArgumentParser(description=__doc__)
for n in ('candidate','ffmpeg','ffprobe'):
 p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
for n,t in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]:
 need(sha(t.read_bytes())==getattr(a,n+'_sha'),'binary pin mismatch')
 if n!='candidate':need(run([t,'-version']).startswith((n+' version 9.1 ').encode()),'wrong oracle version')
cases=[];rejected=[];rate=48000
for ch,layout in [(3,'3.0'),(5,'5.0'),(6,'5.1')]:
 for mode in ('tones','gated','noise'):
  rng=random.Random(6523);n=8192
  def val(i,c):
   if ch==6 and c==3:return .17*math.sin(2*math.pi*53*i/rate)
   if mode=='noise':return (rng.random()-.5)*.24
   return .2*math.sin(2*math.pi*(337+c*211)*i/rate)*(0 if mode=='gated' and 2048<=i<3072 else 1)
  raw=b''.join(struct.pack('<f',val(i,c)) for i in range(n) for c in range(ch))
  src=[ff,'-v','error','-bitexact','-f','f32le','-ar',str(rate),'-ac',str(ch),'-channel_layout',layout,'-i','-','-c:a','aac']
  coded=run([*src,'-aac_pns','0','-b:a',str(96*ch)+'k','-f','adts','-'],raw)
  st=json.loads(run([fp,'-v','error','-f','aac','-show_streams','-of','json','-'],coded))['streams'][0]
  need(st['codec_name']=='aac' and st['profile']=='LC' and st['sample_rate']==str(rate) and st['channels']==ch and st['channel_layout']==layout,'oracle stream shape')
  def packets(data):
   pos=0;out=[]
   while pos<len(data):
    h=data[pos:pos+7];need(len(h)==7 and h[0:2]==b'\xff\xf1' and h[2]>>6==1 and (h[2]>>2)&15==3 and ((h[2]&1)<<2)|(h[3]>>6)==ch and h[6]&3==0,'ADTS header')
    size=((h[3]&3)<<11)|(h[4]<<3)|(h[5]>>5);need(7<size<=7+768*ch and pos+size<=len(data),'AU extent')
    out.append(data[pos+7:pos+size]);pos+=size
   return out
  pk=packets(coded);need(len(pk)==9,'packet count')
  asc=((2<<11)|(3<<7)|(ch<<3)).to_bytes(2,'big')
  def seq(pk,config=asc,duration=1024,step=1024):
   return len(config).to_bytes(4,'big')+config+b''.join(struct.pack('>qII',-93+i*step,duration,len(q))+q for i,q in enumerate(pk))
  args=[fm,'audio-sequence-decode','aac',rate,ch]
  ref=run([ff,'-v','error','-f','aac','-i','-','-c:a','pcm_f32le','-f','f32le','-'],coded);out=run(args,seq(pk))
  need(len(ref)==len(out)==9*1024*ch*4,'PCM extent')
  v=struct.unpack('<'+'f'*(len(ref)//4),ref);w=struct.unpack('<'+'f'*(len(out)//4),out);scores=[]
  for c in range(ch):
   x=struct.pack('<'+'f'*len(v[c::ch]),*v[c::ch]);y=struct.pack('<'+'f'*len(w[c::ch]),*w[c::ch]);m=metric(x,y)
   need(m['snr_db']>=75 and m['peak_abs']<=.001,f'{ch}:{mode}:lane{c} mismatch {m}')
   scores.append(m)
  cases.append(dict(channels=ch,mode=mode,lanes=scores,coded_bytes=len(coded),sha256=sha(coded)))
  if mode=='noise':
   for name,cmd,b in [('truncated',args,seq([pk[0][:-1]])),('missing-elements',args,seq([b'\xe0'])),('config',args,seq(pk,bytes([0,0]))),('duration',args,seq(pk,duration=512)),('clock',args,seq(pk,step=512)),('rate',[fm,'audio-sequence-decode','aac',44100,ch],seq(pk)),('wrong-channel',[fm,'audio-sequence-decode','aac',rate,2],seq(pk)),('encode',[fm,'aac-sequence-encode',rate,ch,'0'],raw)]:
    q=subprocess.run(list(map(str,cmd)),input=b,capture_output=True,timeout=60);need(q.returncode and not q.stdout,name);rejected.append([ch,name])
   rng=random.Random(44);pns_raw=b''.join(struct.pack('<f',(rng.random()-.5)*.24) for _ in range(16384*ch))
   pns=run([*src,'-aac_pns','1','-b:a',str(12*ch)+'k','-f','adts','-'],pns_raw)
   q=subprocess.run(list(map(str,args)),input=seq(packets(pns)),capture_output=True,timeout=60);need(q.returncode and not q.stdout,'PNS-reject');rejected.append([ch,'PNS'])
print(json.dumps(dict(profile='AAC LC 48kHz 3.0/5.0-back/5.1-back no-PNS D',cases=cases,rejected=rejected,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha)))
