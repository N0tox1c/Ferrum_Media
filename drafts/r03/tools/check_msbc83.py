#!/usr/bin/env python3
"""Raw mSBC 16kHz mono 57-byte/120-sample native decoder, independent FFmpeg9.1 encoder corpus."""
import argparse,random,json,subprocess,struct,math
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
 cases=[];rejected=[];wire=None
 for pat in ('noise','pulse','silence','lowpass-noise'):
  r=random.Random(13790+16000+1);v=0;ss=[]
  for i in range(3840):
   x=r.randrange(-10000,10000) if pat=='noise' else (10000 if i%120<60 else -10000) if pat=='pulse' else 0
   if pat=='lowpass-noise':v=(3*v+r.randrange(-10000,10000))//4;x=v
   ss.append(x)
  raw=struct.pack('<'+'h'*len(ss),*ss);w=run([ff,'-v','error','-f','s16le','-ar',16000,'-ac',1,'-i','pipe:0','-c:a','sbc','-msbc',1,'-f','sbc','pipe:1'],raw)
  need(len(w)==32*57 and all(w[i:i+3]==b'\xad\0\0' and w[i+56]&3==0 for i in range(0,len(w),57)),'raw mSBC wire geometry')
  j=json.loads(run([fp,'-v','error','-f','sbc','-show_packets','-show_streams','-show_data','-of','json','pipe:0'],w));need(b''.join(hexdump(x['data']) for x in j['packets'])==w,'reference packet identity');s=j['streams'][0];need(s['codec_name']=='sbc' and int(s['sample_rate'])==16000 and s['channels']==1,'reference format')
  ref=run([ff,'-v','error','-f','sbc','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],w);native=run([fm,'msbc-decode83',16000,1,-17],w);need(len(ref)==len(native)==len(raw),'sample count');need(native==run([fm,'sbc-decode82',16000,1,'msbc-raw',0],w),'named profile entry mismatch')
  cases.append(dict(direction='foreign_decode',rate=16000,channels=1,frames=32,samples_per_frame=120,raw_bytes_per_frame=57,pattern=pat,wire_sha=sha(w),reference_sha=sha(ref),pcm_sha=sha(native),**metric(samples(ref),samples(native))))
  if pat=='noise':wire=w
 one=wire[:57];crc=bytearray(one);crc[3]^=1;reserved1=bytearray(one);reserved1[1]=1;reserved2=bytearray(one);reserved2[2]=1;pad=bytearray(one);pad[-1]|=1;seq=b'\x01\x08'+one+b'\x00';d=[fm,'msbc-decode83',16000,1,0]
 for label,cmd,data in [('empty',d,b''),('truncated',d,one[:-1]),('late-truncated',d,one+one[:-1]),('crc',d,bytes(crc)),('late-crc',d,one+bytes(crc)),('reserved-byte1',d,bytes(reserved1)),('reserved-byte2',d,bytes(reserved2)),('reserved-pad',d,bytes(pad)),('H2-wrapper',d,seq),('trailing-pad-byte',d,one+b'\0'),('wrong-rate',[fm,'msbc-decode83',32000,1,0],one),('wrong-channels',[fm,'msbc-decode83',16000,2,0],one),('clock-overflow',[fm,'msbc-decode83',16000,1,2**63-2],one),('legacy-standard-decode',[fm,'sbc-decode81',16000,1,0],one),('wrong-named-standard',[fm,'sbc-decode82',16000,1,'sbc-mono-loud-b16-s8',0],one),('encoder-not-admitted',[fm,'sbc-encode82',16000,1,'msbc-raw',0],bytes(240))]:
  q=subprocess.run([str(x) for x in cmd],input=data,capture_output=True,timeout=60);need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='Raw mSBC D only, 16k mono 57 bytes/120 samples; H2 wrapper not supported. E excluded: direct source fullband noise RMS1664.3086>1500 and corr.960492<.97; unchanged quality gates.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected)))
if __name__=='__main__':main()
