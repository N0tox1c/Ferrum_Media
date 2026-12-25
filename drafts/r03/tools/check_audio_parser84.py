"""Named mSBC raw and Ulead DV audio-only DIF packet framing tests.
Synthetic FFmpeg9.1 encoder mSBC and authored DV DIF, pinned FFprobe oracle.
"""
import argparse,hashlib,json,random,struct,subprocess
from fractions import Fraction
from pathlib import Path
from check_dvaudio83 import fixture as dv_frame, wave as dv_wave
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):
 q=subprocess.run(cmd,input=b,capture_output=True,timeout=60)
 assert q.returncode==0,(cmd,q.stderr[-3000:])
 return q.stdout
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
cases=[];reject=[]
def compare(mode,label,wire,wrapped,formats,rate,durations,chunk_sizes):
 r=json.loads(run([a.ffprobe,'-v','error']+formats+['-show_packets','-show_streams','-show_entries','packet=size,pts,dts,duration,pos,data_hash:stream=codec_name,time_base,sample_rate,channels','-show_data_hash','SHA256','-of','json','pipe:0'],wrapped))
 s=r['streams'][0]
 assert (s['codec_name'],int(s['sample_rate']),s['channels'])==('sbc' if mode=='msbc-raw' else 'dvaudio',rate,1 if mode=='msbc-raw' else 2)
 clock=Fraction(s['time_base'])*rate
 offset=0;pts=0;base=int(r['packets'][0]['pos']);want=b''
 assert len(r['packets'])==len(durations)
 for ref,dur in zip(r['packets'],durations):
  n=int(ref['size']);v=wire[offset:offset+n]
  assert n and len(v)==n and int(ref['pos'])==offset+base and ref['data_hash']=='SHA256:'+sha(v),(mode,label,ref)
  assert (Fraction(ref['pts'])*clock,Fraction(ref['dts'])*clock,Fraction(ref['duration'])*clock)==(pts,pts,dur),(mode,label,ref,clock)
  want+=struct.pack('<IqqQ',n,pts,dur,offset)+v;offset+=n;pts+=dur
 assert offset==len(wire)
 for c in chunk_sizes:
  got=run([a.candidate,'audio-parse84',mode,str(c)],wire)
  assert got==want,(mode,label,c)
  cases.append([mode,label,c,len(durations),pts,sha(got)])
def mutate(b,at,value):return b[:at]+bytes([value])+b[at+1:]
def check_bad(mode,label,b):
 for c in (1,57,65536):
  q=subprocess.run([a.candidate,'audio-parse84',mode,str(c)],input=b,capture_output=True,timeout=15)
  assert q.returncode and not q.stdout,(mode,label,c)
  reject.append([mode,label,c])
for frames,pat in ((1,'silence'),(2,'extrema'),(17,'noise'),(32,'pulse'),(65,'noise'),(129,'noise')):
 r=random.Random(13790+frames)
 pcm=struct.pack('<'+'h'*(120*frames),*[0 if pat=='silence' else (-32768,32767,0)[i%3] if pat=='extrema' else 10000 if pat=='pulse' and i%120<60 else -10000 if pat=='pulse' else r.randrange(-10000,10000) for i in range(120*frames)])
 w=run([a.ffmpeg,'-v','error','-f','s16le','-ar','16000','-ac','1','-i','pipe:0','-c:a','sbc','-msbc','1','-f','sbc','pipe:1'],pcm)
 assert len(w)==frames*57 and all(w[i:i+3]==b'\xad\0\0' and w[i+56]&3==0 for i in range(0,len(w),57))
 compare('msbc-raw',pat+'-'+str(frames),w,w,['-f','sbc'],16000,[120]*frames,(1,2,3,7,56,57,58,128,4096,65536))
b=w[:57]
for label,wire in [('empty',b''),('partial',b[:-1]),('late-partial',b+b[:-1]),('CRC',mutate(b,3,b[3]^1)),('scale-CRC',mutate(b,4,b[4]^1)),('header-one',mutate(b,1,1)),('header-two',mutate(b,2,1)),('pad',mutate(b,56,b[56]|1)),('late-pad',b+mutate(b,56,b[56]|2)),('H2-wrapper',b'\x01\x08'+b+b'\0'),('trailing-byte',b+b'\0'),('SBC-sync',mutate(b,0,0x9c))]:
 check_bad('msbc-raw',label,wire)
for half,mode,countslist in ((5,'dv-ntsc-locked16',([20],[22],[20,22,22,20,22])),(6,'dv-pal-locked16',([24],[24]*4))):
 size=2*half*9*80
 for pattern in ('noise','marker','extrema','isolate','silence'):
  for counts in countslist:
   rng=random.Random(13790+half+len(counts))
   raw=b''.join(dv_frame(half,c,pattern,rng) for c in counts)
   compare(mode,pattern+'-'+str(counts),raw,dv_wave(half,raw),['-f','wav','-max_size',str(size)],48000,[(1580+c if half==5 else 1920) for c in counts],(1,3,79,80,81,719,size-1,size,size+1,65536))
 raw=dv_frame(half,20 if half==5 else 24,'marker',random.Random(1))
 for label,offset,value in [('ID',0,0),('sequence',1,0x17),('index',2,1),('source-pack',243,0),('locked-count',244,0x55),('channel-mode',245,0x1f),('system',246,0xe0 if half==5 else 0xc0),('nonlinear-mode',247,0xc1),('rate',247,0xc8),('control-pack',323,0),('emphasis',324,0x3d),('fade',325,0xdf),('reverse',326,0x20),('second-lane-source',half*720+(0 if half%2 else 240)+3,0)]:
  check_bad(mode,label,mutate(raw,offset,value))
 for label,wire in [('empty',b''),('truncated',raw[:-1]),('trailing',raw+b'x'),('late-truncated',raw+raw[:-1]),('wrong-profile',dv_frame(6 if half==5 else 5,24 if half==5 else 20,'noise',random.Random(1))),('mSBC',b)]:
  check_bad(mode,label,wire)
print(json.dumps(dict(profile='Named mSBC 57B AD0000 raw CRC8/pad, 16kHz mono 120 samples; separate from existing standard SBC parser. Ulead DV audio-only DIF locked16/48k stereo one frame 7200 NTSC or 8640 PAL, AAUX verified, sample durations 1600/1602/1920; WAV oracle forced one frame per demux packet. No H2 wrapper, resync, whole DV extraction, nonlinear PCM or entropy claim.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
