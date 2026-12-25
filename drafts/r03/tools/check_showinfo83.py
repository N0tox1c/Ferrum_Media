"""FFmpeg9.1 BSF packet diagnostics and actual null transfer, synthetic only."""
import argparse,hashlib,json,re,struct,subprocess,tempfile,zlib
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):
 q=subprocess.run(cmd,input=b,capture_output=True,timeout=60)
 assert q.returncode==0,(cmd,q.stderr[-3000:])
 return q.stdout,q.stderr
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version'])[0].startswith((k+' version 9.1 ').encode())
cases=[];reject=[]
pattern=re.compile(rb'\[showinfo @ [^\]]+\] n:\s*(\d+) size:\s*(\d+) pts:(\S+) pt:(\S+) dts:(\S+) dt:(\S+) ds:(\S+) d:(\S+) adler32:0x([0-9a-f]+)')
def compare(label,src,format):
 base=[a.ffmpeg,'-hide_banner','-nostdin','-loglevel','info','-copyts','-f',format,'-i',str(src),'-map','0:0','-c','copy']
 wire,logs=run(base+['-bsf','showinfo','-f','data','pipe:1'])
 unchanged,_=run(base+['-bsf','null','-f','data','pipe:1'])
 plain,_=run(base+['-f','data','pipe:1'])
 assert wire==unchanged==plain and wire,label
 probe=json.loads(run([a.ffprobe,'-v','error','-f',format,'-show_streams','-show_entries','stream=time_base','-of','json',str(src)])[0])
 num,den=map(int,probe['streams'][0]['time_base'].split('/'))
 idx=0;fixture=b'';expected=b''
 def stamp(v):return -(1<<63) if v==b'NOPTS' else int(v)
 for ordinal,(n,size,pts,pt,dts,dt,ds,d,checksum) in enumerate(pattern.findall(logs)):
  n,size=int(n),int(size);checksum=int(checksum,16)
  assert n==ordinal
  payload=wire[idx:idx+size];idx+=size;assert len(payload)==size
  assert zlib.adler32(payload,0)==checksum,(label,n)
  h=struct.pack('<Iqqq',size,stamp(pts),stamp(dts),stamp(ds))
  fixture+=h+payload;expected+=struct.pack('<QI',n,checksum)+h+payload
  for ticks,seconds in [(pts,pt),(dts,dt),(ds,d)]:
   if ticks==b'NOPTS':assert seconds==b'NOPTS'
   else:
    # %g diagnostic time strings round to limited significant digits;
    # candidate retains exact ticks and rational base instead.
    t=int(ticks)*num/den;assert abs(t-float(seconds))<=max(1e-6,abs(t)*1e-5),(label,t,seconds,num,den)
 assert idx==len(wire) and idx>0,(label,logs[-2000:])
 for name,out in [('showinfo',expected),('null',fixture)]:
  got=run([a.candidate,'diagnostic83',name,str(num),str(den)],fixture)[0]
  assert got==out,(label,name)
  cases.append([label,name,len(pattern.findall(logs)),len(wire),sha(got)])
 return fixture,num,den
with tempfile.TemporaryDirectory() as d:
 d=Path(d)
 for n in (1,3,7,1024,1025,5551,5552,5553,12000,65537):
  x=d/'data.bin';x.write_bytes(bytes((i*73+n)%256 for i in range(n)))
  compare('binary-'+str(n),x,'data')
 for r,w,h in ((2,32,32),(25,64,48),(30,80,48),(2,320,240)):
  x=d/'mpeg.m2v';run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc2=s={w}x{h}:r={r}:d=1','-c:v','mpeg2video','-g','4','-f','mpeg2video','-y',str(x)])
  compare('mpeg2-'+str(r),x,'mpegvideo')
 for r,bframes in ((25,2),(30,1)):
  x=d/'reorder.mp4';run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc2=s=64x48:r={r}:d=0.4','-c:v','mpeg4','-bf',str(bframes),'-g','12','-y',str(x)])
  compare('mpeg4-mp4-reorder-'+str(r),x,'mov')
 for rate,ch in ((8000,1),(44100,2),(48000,1)):
  x=d/'pcm.wav';run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'aevalsrc=0.1*sin(2*PI*193*t):s={rate}:d=0.2','-ac',str(ch),'-c:a','pcm_s16le','-y',str(x)])
  compare('pcm-'+str(rate)+'-'+str(ch),x,'wav')
 x=d/'sub.srt';x.write_text('1\n00:00:00,000 --> 00:00:01,000\nTEST ONE\n\n2\n00:00:02,125 --> 00:00:03,250\nTEST TWO\n')
 fixture,num,den=compare('srt',x,'srt')
 for label,b,n,d in [('empty',b'',1,1),('short',fixture[:27],num,den),('truncated',fixture[:-1],num,den),('clock-zero',fixture,0,den),('clock-zero-den',fixture,num,0),('size-limit',struct.pack('<Iqqq',(4<<20)+1,0,0,0),1,1),('negative-duration',struct.pack('<Iqqq',1,0,0,-1)+b'x',1,1)]:
  for name in ('showinfo','null'):
   q=subprocess.run([a.candidate,'diagnostic83',name,str(n),str(d)],input=b,capture_output=True,timeout=10)
   assert q.returncode!=0 and not q.stdout,(label,name)
   reject.append([label,name])
print(json.dumps(dict(profile='showinfo structured packet index,size,signed or absent rational PTS/DTS/duration and seed-zero Adler32; null complete packet pass-through; FFmpeg raw packet output exact on synthetic binary/MPEG2/MPEG4 B-frame MP4/PCM/SRT, no global log formatting claim',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
