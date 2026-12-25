#!/usr/bin/env python3
"""AAC-LC expanded surround foreign raw AU decode, explicit no PNS."""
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
for rate in (32000,44100,48000):
 for ch,layout in [(3,'3.0'),(4,'4.0'),(5,'5.0'),(6,'5.1'),(8,'7.1')]:
  if rate==48000 and ch in (3,5,6):continue
  cfg=12 if ch==8 else ch;idx={32000:5,44100:4,48000:3}[rate];asc=((2<<11)|(idx<<7)|(cfg<<3)).to_bytes(2,'big')
  for mode in ('tones','gated','noise'):
   rng=random.Random(6523);n=8192
   def val(i,c):
    if ch>=6 and c==3:return .17*math.sin(2*math.pi*53*i/rate)
    if mode=='noise':return (rng.random()-.5)*.24
    return .2*math.sin(2*math.pi*(337+c*211)*i/rate)*(0 if mode=='gated' and 2048<=i<3072 else 1)
   raw=b''.join(struct.pack('<f',val(i,c)) for i in range(n) for c in range(ch))
   src=[ff,'-v','error','-bitexact','-f','f32le','-ar',str(rate),'-ac',str(ch),'-channel_layout',layout,'-i','-','-c:a','aac']
   def foreign(pcm,pns,bitrate,decode=False):
    with tempfile.TemporaryDirectory() as d:
     f=Path(d)/'fixture.mp4'
     run([*src,'-aac_pns',str(pns),'-b:a',str(bitrate)+'k','-use_editlist','0','-f','mp4',f],pcm)
     meta=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_data','-of','json',f]))
     st=meta['streams'][0];need(st['codec_name']=='aac' and st['profile']=='LC' and st['sample_rate']==str(rate) and st['channels']==ch and st['channel_layout']==layout,'oracle stream shape')
     extra=bytes.fromhex(''.join(line.split(':',1)[1].split('  ',1)[0].strip().replace(' ','') for line in st['extradata'].splitlines() if ':' in line))
     need(extra==asc+bytes.fromhex('56e500'),'foreign ASC must signal absent SBR/PS')
     data=f.read_bytes();pk=[]
     for q in meta['packets']:
      pos=int(q['pos']);size=int(q['size']);need(0<size<=768*ch and pos+size<=len(data),'AAC raw packet extent');pk.append(data[pos:pos+size])
     ref=run([ff,'-v','error','-i',f,'-c:a','pcm_f32le','-f','f32le','-']) if decode else b''
     return pk,ref
   pk,ref=foreign(raw,0,96*ch,True);need(len(pk)==9,'packet count')
   def seq(pk,config=asc,duration=1024,step=1024):
    return len(config).to_bytes(4,'big')+config+b''.join(struct.pack('>qII',-93+i*step,duration,len(q))+q for i,q in enumerate(pk))
   args=[fm,'audio-sequence-decode','aac',rate,ch]
   out=run(args,seq(pk));need(len(ref)==len(out)==9*1024*ch*4,'PCM extent')
   v=struct.unpack('<'+'f'*(len(ref)//4),ref);w=struct.unpack('<'+'f'*(len(out)//4),out);scores=[]
   for c in range(ch):
    x=struct.pack('<'+'f'*len(v[c::ch]),*v[c::ch]);y=struct.pack('<'+'f'*len(w[c::ch]),*w[c::ch]);m=metric(x,y)
    need(m['snr_db']>=75 and m['peak_abs']<=.001,f'{rate}:{ch}:{mode}:lane{c} mismatch {m}')
    scores.append(m)
   cases.append(dict(rate=rate,channels=ch,mode=mode,lanes=scores,coded_bytes=sum(map(len,pk)),sha256=sha(b''.join(pk))))
   if mode=='noise':
    badcfg=((2<<11)|(idx<<7)|(7<<3)).to_bytes(2,'big')
    for name,cmd,b in [('truncated',args,seq([pk[0][:-1]])),('missing-elements',args,seq([b'\xe0'])),('config7',args,seq(pk,badcfg)),('duration',args,seq(pk,duration=512)),('clock',args,seq(pk,step=512)),('rate',[fm,'audio-sequence-decode','aac',44100 if rate==48000 else 48000,ch],seq(pk)),('wrong-channel',[fm,'audio-sequence-decode','aac',rate,2],seq(pk)),('encode',[fm,'aac-sequence-encode',rate,ch,'0'],raw)]:
     q=subprocess.run(list(map(str,cmd)),input=b,capture_output=True,timeout=60);need(q.returncode and not q.stdout,name);rejected.append([rate,ch,name])
print(json.dumps(dict(profile='AAC LC 32/44.1/48kHz new 4.0/7.1(config12) plus lower-rate 3.0/5.0/5.1 no-PNS D',cases=cases,rejected=rejected,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha)))
