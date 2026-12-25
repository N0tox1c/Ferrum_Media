#!/usr/bin/env python3
"""Native AAC-LC surround encoder, 3.0/4.0/5.0, no PNS, fixed long windows."""
import argparse,json,math,random,struct,subprocess
from pathlib import Path
from check_aac_encode10 import sha,need,run,metric,packetize
p=argparse.ArgumentParser(description=__doc__)
for n in ('candidate','ffmpeg','ffprobe'):
 p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
for n,t in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]:
 need(sha(t.read_bytes())==getattr(a,n+'_sha'),'binary pin mismatch')
 if n!='candidate':need(run([t,'-version']).startswith((n+' version 9.1 ').encode()),'wrong oracle version')
cases=[];rejected=[]
for rate in (96000,88200,64000,24000,22050,16000,12000,11025,8000,7350):
 for ch,layout in [(3,'3.0'),(4,'4.0'),(5,'5.0')]:
  for mode in ('tones','gated','noise','coherent'):
   n=6;origin=-93;rng=random.Random(69000+rate+ch)
   pcm=[]
   for i in range(n*1024):
    shared=.22*math.sin(2*math.pi*523*i/rate)
    for c in range(ch):
     if mode=='noise':v=(rng.random()-.5)*.24
     else:v=.22*math.sin(2*math.pi*(337+c*211)*i/rate)+.09*math.sin(2*math.pi*(997+c*173)*i/rate)
     if mode=='gated' and 2048<=i<3072:v=0.
     if mode=='coherent':v=shared+.04*v
     pcm.append(v)
   raw=struct.pack('<'+'f'*len(pcm),*pcm)
   args=[fm,'aac-surround-indexed-encode',rate,ch,origin]
   coded=run(args,raw);asc,rows,adts=packetize(coded,rate,ch,origin,n)
   st=json.loads(run([fp,'-v','error','-f','aac','-i','-','-show_streams','-of','json'],adts))['streams'][0]
   need(st['codec_name']=='aac' and st['profile']=='LC' and st['sample_rate']==str(rate) and st['channels']==ch and st['channel_layout']==layout,'ffprobe layout/profile')
   ref=run([ff,'-v','error','-f','aac','-i','-','-c:a','pcm_f32le','-f','f32le','-'],adts)
   native=run([fm,'audio-sequence-decode','aac',rate,ch],coded)
   need(len(ref)==len(native)==(n+1)*1024*ch*4,'coded samples')
   r=struct.unpack('<'+'f'*(len(ref)//4),ref);v=struct.unpack('<'+'f'*(len(native)//4),native)
   scores=[]
   for c in range(ch):
    def lane(x):return struct.pack('<'+'f'*len(x[c::ch]),*x[c::ch])
    quality=metric(lane(pcm),lane(r[1024*ch:]));cross=metric(lane(r),lane(v))
    need(quality['snr_db']>=22 and quality['peak_abs']<=.12,f'{rate}:{ch}:{mode}:lane{c} source quality {quality}')
    need(cross['snr_db']>=75 and cross['peak_abs']<=.001,f'{rate}:{ch}:{mode}:lane{c} cross {cross}')
    scores.append(dict(quality=quality,crossread=cross))
   cases.append(dict(rate=rate,channels=ch,mode=mode,coded_packets=len(rows),coded_bytes=sum(len(q) for _,_,q in rows),lanes=scores,sha256=sha(coded)))
   if mode=='noise':
    bad=[('partial',args,raw[:-4]),('nan',args,struct.pack('<f',float('nan'))+raw[4:]),('range',args,struct.pack('<f',1.125)+raw[4:]),('old-default',[fm,'aac-sequence-encode',rate,ch,origin],raw),('old-surround',[fm,'aac-surround-sequence-encode',rate,ch,origin],raw),('invalid-rate',[fm,'aac-surround-indexed-encode',16001,ch,origin],raw),('invalid-channel',[fm,'aac-surround-indexed-encode',rate,6,origin],raw)]
    for name,cmd,b in bad:
     q=subprocess.run(list(map(str,cmd)),input=b,capture_output=True,timeout=60);need(q.returncode and not q.stdout,name);rejected.append([rate,ch,name])
print(json.dumps(dict(profile='AAC LC additional 10 indexed rates 7.35–96kHz 3.0/4.0/5.0-back native no-PNS long-window encoder, 256–480kbps/ch target',cases=cases,rejected=rejected,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha)))
