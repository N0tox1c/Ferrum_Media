#!/usr/bin/env python3
"""AAC-LC surround actual PNS decode at the additional eight indexed clocks."""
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
cases=[];rejected=[]
import tempfile
rates=(96000,88200,64000,48000,44100,32000,24000,22050,16000,12000,11025,8000,7350)
# PNS deliberately synthesizes random vectors. Qualify against long-window RMS,
# differenced signal RMS (high-pass spectral energy), lag correlations and
# inter-channel coherence instead of false sample-identical claims.
for rate in (96000,88200,64000,24000,22050,16000,12000,11025):
 for ch,layout in [(3,'3.0'),(4,'4.0'),(5,'5.0'),(6,'5.1'),(8,'7.1')]:
  cfg=12 if ch==8 else ch;idx=rates.index(rate);asc=((2<<11)|(idx<<7)|(cfg<<3)).to_bytes(2,'big')
  for mode in ('noise','coherent'):
   rng=random.Random(6523);n=32768
   vals=[]
   for i in range(n):
    x=(rng.random()-.5)*.24
    for c in range(ch):
     if ch>=6 and c==3: v=.17*math.sin(2*math.pi*53*i/rate)
     elif mode=='coherent':v=x*.8+(.2*(rng.random()-.5)*.24)
     else:v=(rng.random()-.5)*.24
     vals.append(v)
   raw=struct.pack('<'+'f'*len(vals),*vals)
   src=[ff,'-v','error','-bitexact','-f','f32le','-ar',str(rate),'-ac',str(ch),'-channel_layout',layout,'-i','-','-c:a','aac']
   with tempfile.TemporaryDirectory() as d:
    f=Path(d)/'fixture.mp4'
    run([*src,'-aac_pns','1','-b:a',str(min(16,max(8,rate//2500))*ch)+'k','-use_editlist','0','-f','mp4',f],raw)
    meta=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_data','-of','json',f]))
    st=meta['streams'][0];need(st['codec_name']=='aac' and st['profile']=='LC' and st['sample_rate']==str(rate) and st['channels']==ch and st['channel_layout']==layout,'oracle stream shape')
    extra=bytes.fromhex(''.join(line.split(':',1)[1].split('  ',1)[0].strip().replace(' ','') for line in st['extradata'].splitlines() if ':' in line));need(extra==asc+bytes.fromhex('56e500'),'foreign ASC')
    data=f.read_bytes();pk=[]
    for q in meta['packets']:
     pos=int(q['pos']);size=int(q['size']);need(0<size<=768*ch and pos+size<=len(data),'AAC raw packet extent');pk.append(data[pos:pos+size])
    ref=run([ff,'-v','error','-i',f,'-c:a','pcm_f32le','-f','f32le','-'])
   def seq(packets=pk,config=extra,duration=1024,step=1024):
    return len(config).to_bytes(4,'big')+config+b''.join(struct.pack('>qII',-93+i*step,duration,len(q))+q for i,q in enumerate(packets))
   args=[fm,'audio-sequence-decode','aac-pns',rate,ch]
   old=subprocess.run(list(map(str,[fm,'audio-sequence-decode','aac',rate,ch])),input=seq(),capture_output=True,timeout=60);need(old.returncode and not old.stdout and b'PNS' in old.stderr,'must prove actual PNS');rejected.append([rate,ch,mode,'strict-no-PNS'])
   out=run(args,seq());need(len(out)==len(ref)==len(pk)*1024*ch*4,'PCM extent');need(run(args,seq())==out,'deterministic PNS')
   v=struct.unpack('<'+'f'*(len(ref)//4),ref);w=struct.unpack('<'+'f'*(len(out)//4),out);need(all(math.isfinite(x) for x in w),'finite')
   # omit encoder priming and trailing padding, equally for both signals
   v=[v[c+1024*ch:-1024*ch:ch] for c in range(ch)];w=[w[c+1024*ch:-1024*ch:ch] for c in range(ch)]
   def rms(x):return math.sqrt(sum(t*t for t in x)/len(x))
   def corr(x,y):return sum(a*b for a,b in zip(x,y))/max(math.sqrt(sum(a*a for a in x)*sum(b*b for b in y)),1e-30)
   scores=[]
   for c in range(ch):
    x=v[c];y=w[c];r=20*math.log10(rms(y)/rms(x))
    dx=[b-a for a,b in zip(x,x[1:])];dy=[b-a for a,b in zip(y,y[1:])]
    hp=20*math.log10(rms(dy)/rms(dx))
    lag=max(abs(corr(x[:-k],x[k:])-corr(y[:-k],y[k:])) for k in (1,2,4,8,16))
    print(rate,ch,mode,c,r,hp,lag,file=__import__('sys').stderr)
    need(abs(r)<=.1 and abs(hp)<=.1 and lag<=.02,'PNS spectral envelope')
    if ch>=6 and c==3:
     m=metric(struct.pack('<'+'f'*len(x),*x),struct.pack('<'+'f'*len(y),*y));need(m['snr_db']>=75 and m['peak_abs']<=.001,'LFE exact comparator')
    scores.append(dict(rms_db_delta=r,highpass_db_delta=hp,max_lag_delta=lag))
   coh=max(abs(corr(v[i],v[j])-corr(w[i],w[j])) for i in range(ch) for j in range(i))
   need(coh<=.08,f'interchannel PNS coherence {coh}')
   cases.append(dict(rate=rate,channels=ch,mode=mode,lanes=scores,max_coherence_delta=coh,sha256=sha(b''.join(pk))))
   if mode=='noise':
    for name,b in [('truncated',seq([pk[0][:-1]])),('missing-elements',seq([b'\xe0'])),('duration',seq(duration=512)),('clock',seq(step=512)),('active-sbr',seq(config=asc+bytes.fromhex('56e580')))]:
     q=subprocess.run(list(map(str,args)),input=b,capture_output=True,timeout=60);need(q.returncode and not q.stdout,name);rejected.append([rate,ch,name])
# Controlled raw-AU vector, known noise books and MS flag for common
# long-window CPE. SCE uses one separate PNS band. Gains differ by
# 4 quarter-power steps => right channel RMS precisely twice left.
def pns_au(ms):
 fields=[]
 def b(x,n): fields.append(format(x,'0'+str(n)+'b'))
 def info():b(0,1);b(0,2);b(0,1);b(1,6);b(0,1)
 def ics(gain,common):
  b(gain,8)
  if not common:info()
  b(13,4);b(1,5);b(256,9);b(0,1);b(0,1);b(0,1)
 b(0,3);b(0,4);ics(146,False)
 b(1,3);b(0,4);b(1,1);info();b(2 if ms else 0,2)
 ics(146,True);ics(150,True);b(7,3)
 bits=''.join(fields);bits+='0'*(-len(bits)%8)
 return int(bits,2).to_bytes(len(bits)//8,'big')
def crafted(rate,ms):
 idx=rates.index(rate);au=pns_au(ms);asc=((2<<11)|(idx<<7)|(3<<3)).to_bytes(2,'big');pk=[au]*24
 seq=len(asc).to_bytes(4,'big')+asc+b''.join(struct.pack('>qII',i*1024,1024,len(q))+q for i,q in enumerate(pk))
 length=len(au)+7
 hdr=bytes([0xff,0xf1,(1<<6)|(idx<<2),((3&3)<<6)|(length>>11),(length>>3)&255,((length&7)<<5)|0x1f,0xfc])
 f=run([ff,'-v','error','-f','aac','-i','-','-c:a','pcm_f32le','-f','f32le','-'],(hdr+au)*len(pk))
 g=run([fm,'audio-sequence-decode','aac-pns',rate,3],seq)
 need(len(f)==len(g)==24*1024*3*4,'controlled CPE sample size')
 rows=[]
 for label,buf in (("ffmpeg",f),("native",g)):
  vals=struct.unpack('<'+'f'*(len(buf)//4),buf)
  x=vals[3072:-3072:3];y=vals[3073:-3072:3];z=vals[3074:-3072:3]
  ratio=rms(y)/rms(x);coh=corr(x,y);cross=abs(corr(x,z))
  print('controlled',ms,ratio,coh,cross,file=__import__('sys').stderr);need(.999<ratio/2<1.001 if ms and label=='native' else 1.6<ratio<2.5,'controlled PNS gain ratio')
  need(coh>.99999 if ms and label=='native' else abs(coh)<.4,'controlled PNS MS coherence')
  need(cross<.4,'controlled PNS separate element correlation')
  rows.append(dict(implementation=label,ratio=ratio,coherence=coh,separate=cross,pcm_sha256=sha(buf)))
 cases.append(dict(rate=rate,controlled_pns_ms=ms,metrics=rows,sha256=sha(au)))
# FFmpeg9.1 does not implement same-vector M/S PNS on this vector. Report
# the divergence explicitly; native correlation is an algebraic requirement,
# not a claim of waveform parity with this oracle.
for rate in (96000,88200,64000,24000,22050,16000,12000,11025):
 crafted(rate,True);crafted(rate,False)
 need(cases[-2]['metrics'][0]['pcm_sha256']==cases[-1]['metrics'][0]['pcm_sha256'],'oracle M/S PNS behavior changed')
 need(cases[-2]['metrics'][1]['pcm_sha256']!=cases[-1]['metrics'][1]['pcm_sha256'],'native M/S PNS flag ignored')
# FFmpeg9.1 did not generate actual PNS for these two sample clocks
# across 3/4/5/6/8 channels in the attempted bitrate sweep. Keep them
# outside the PNS profile; existing no-PNS D remains available.
for rate in (7350,8000):
 idx=rates.index(rate)
 for ch in (3,4,5,6,8):
  cfg=12 if ch==8 else ch;asc=((2<<11)|(idx<<7)|(cfg<<3)).to_bytes(2,'big')
  b=len(asc).to_bytes(4,'big')+asc
  q=subprocess.run(list(map(str,[fm,'audio-sequence-decode','aac-pns',rate,ch])),input=b,capture_output=True,timeout=60)
  need(q.returncode and not q.stdout and b'no factory supports this configuration' in q.stderr,'unqualified low-clock surround PNS admitted')
  rejected.append([rate,ch,'unqualified-low-clock-PNS'])
print(json.dumps(dict(profile='AAC LC opt-in surround PNS statistical decoder at eight additional indexed rates, 11.025–96kHz',cases=cases,rejected=rejected,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha)))
