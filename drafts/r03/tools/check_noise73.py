"""FFmpeg noise BSF constant byte amount / indexed packet drop. Synthetic PCM/rawvideo."""
import argparse,hashlib,json,random,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(cmd,input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
cases=[];reject=[]
def compare(label,params,raw,selector,settings):
 meta=json.loads(run([a.ffprobe,'-v','error']+params+['-show_packets','-show_entries','packet=size,pts,dts,duration,data_hash','-show_data_hash','SHA256','-of','json','pipe:0'],raw))
 packets=[];pos=0
 for q in meta['packets']:
  n=int(q['size']);v=raw[pos:pos+n];assert q['data_hash']=='SHA256:'+sha(v);packets.append(v);pos+=n
 assert pos==len(raw)
 inp=b''.join(struct.pack('<I',len(v))+v for v in packets)
 for amount,period,phase in settings:
  drop='' if not period else f':drop=eq(mod(n\\,{period})\\,{phase})'
  opt=f'noise=amount={amount}'+drop
  ff=[a.ffmpeg,'-v','error']+params+['-i','pipe:0','-map',selector,'-c','copy','-bsf',opt]
  ref=run(ff+['-f','data','pipe:1'],raw)
  got=run([a.candidate,'noise73',str(amount),str(period),str(phase)],inp)
  off=0;expected=[];data=bytearray()
  for i,q in enumerate(packets):
   if period and i%period==phase:continue
   idx,n=struct.unpack_from('<QI',got,off);off+=12;assert idx==i and n==len(q)
   v=got[off:off+n];off+=n;data.extend(v)
   p=meta['packets'][i];expected.append((int(p['dts']),int(p['pts']),int(p['duration']),n))
  assert off==len(got) and data==ref,(label,amount,period,phase)
  rows=run(ff+['-f','framecrc','pipe:1'],raw).decode().splitlines();observed=[]
  for line in rows:
   if not line.startswith('#'):
    f=line.split(',');observed.append(tuple(int(v) for v in f[1:5]))
  assert observed==expected,(label,amount,period,phase,observed[:3],expected[:3])
  cases.append([label,amount,period,phase,len(packets),len(expected),sha(data)])
settings=[(0,0,0),(1,0,0),(2,0,0),(3,0,0),(11,0,0),(2147483647,0,0),(0,3,0),(5,3,0),(7,4,1),(3,2,1),(0,1,0),(1,1,0)]
rng=random.Random(73)
for rate,c in ((8000,1),(44100,2),(48000,2)):
 raw=rng.randbytes(1024*7+2*c);compare(['pcm',rate,c],['-f','s16le','-sample_rate',str(rate),'-ch_layout','mono' if c==1 else 'stereo'],raw,'0:a',settings)
for w,h in ((17,13),(32,30),(64,48)):
 raw=rng.randbytes(w*h*3*9);compare(['rawvideo',w,h],['-f','rawvideo','-pixel_format','rgb24','-video_size',f'{w}x{h}','-framerate','25'],raw,'0:v',settings)
# Exercise 32-bit accumulator wrap, with enough high bytes to cross 2^32.
raw=b'\xff'*(16777216+1024);compare('u32-wrap',['-f','s16le','-sample_rate','8000','-ch_layout','mono'],raw,'0:a',[(3,0,0)])
valid=struct.pack('<I',3)+b'abc'
for label,params,b in [('zero',('1','0','0'),bytes(4)),('empty',('1','0','0'),b''),('truncated',('1','0','0'),valid[:-1]),('tail',('1','0','0'),valid+b'x'),('amount',('2147483648','0','0'),valid),('period',('1','2147483648','0'),valid),('phase',('1','3','3'),valid),('phase-no-drop',('1','0','1'),valid),('negative',('-1','0','0'),valid),('over-packet',('1','0','0'),struct.pack('<I',(4<<20)+1)+bytes((4<<20)+1))]:
 r=subprocess.run([a.candidate,'noise73',*params],input=b,capture_output=True,timeout=15);assert r.returncode and not r.stdout,label;reject.append(label)
print(json.dumps(dict(profile='noise constant amount 0..INT_MAX, optional modulo-index loss eq(mod(n,period),phase), wrapping u32 byte accumulator, retained packet metadata; no expression VM',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
