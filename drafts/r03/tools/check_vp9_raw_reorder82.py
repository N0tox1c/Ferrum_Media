"""VP9 raw reorder vs pinned FFmpeg9.1: reconstruct show-existing from
native synthetic ALTREF streams, then independently compare display bytes."""
import argparse,hashlib,json,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(list(map(str,cmd)),input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
def split(d):
 m=d[-1];n=(m&7)+1;mag=((m>>3)&3)+1;ix=2+n*mag
 if m&224!=192 or len(d)<ix or d[-ix]!=m:return [d]
 sizes=[int.from_bytes(d[-ix+1+i*mag:-ix+1+(i+1)*mag],'little')for i in range(n)]
 assert min(sizes)>0 and sum(sizes)==len(d)-ix
 out=[]
 for k in sizes:out.append(d[:k]);d=d[k:]
 return out
def unpack(d):
 out=[]
 while d:
  n=struct.unpack_from('>I',d)[0];assert 0<n and len(d)>=4+n;out.append(d[4:4+n]);d=d[4+n:]
 return out
def ivf(w,h,seq):
 h0=struct.pack('<4sHH4sHHIIII',b'DKIF',0,32,b'VP90',w,h,25,1,len(seq),0)
 return h0+b''.join(struct.pack('<IQ',len(v),i)+v for i,v in seq)
def records(seq):
 return b''.join(struct.pack('<qIB',i,len(v),int(key))+v for i,v,key in seq)
def read_records(x):
 out=[]
 while x:
  i,n,k=struct.unpack_from('<qIB',x);assert len(x)>=13+n and n>0;out.append((i,x[13:13+n],k));x=x[13+n:]
 return out
def decode(w,h,seq):
 return run([a.ffmpeg,'-v','error','-xerror','-f','ivf','-i','pipe:0','-fps_mode','passthrough','-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:1'],ivf(w,h,seq))
cases=[];reject=[];saved=[]
for w,h,n in ((16,16,4),(32,32,5),(48,32,8),(64,48,12),(96,64,16)):
 for style in ('flat','gradient'):
  raw=b''.join(bytes([120+i])*(w*h*3//2) if style=='flat' else bytes((16+x*2+y*3+i*2)%220+16 for y in range(h) for x in range(w))+bytes([100+i])*(w*h//2) for i in range(n))
  p0=unpack(run([a.candidate,'vp9-altref-encode61',w,h,n],raw));assert len(p0)==n
  seq=[];pending=None;shown=[]
  for i,v in enumerate(p0):
   parts=split(v)
   if len(parts)==2:
    assert pending is None and parts[0][0]&14==4 and parts[1][0]&14==6
    pending=len(seq);seq.append([None,parts[0],0]);seq.append([i,parts[1],0])
   elif v[0]&8:
    assert pending is not None and len(v)==1
    seq[pending][0]=i;pending=None;shown.append(i)
   else:seq.append([i,v,int(i==0)])
  assert pending is None and shown
  wire=ivf(w,h,[(i,v)for i,v,k in seq])
  # Force output muxer DTS=0 only after reorder, preventing CLI's normal
  # nonmonotonic DTS correction from clamping raw filter output PTS.
  cmd=[a.ffmpeg,'-v','error','-f','ivf','-i','pipe:0','-map','0:v','-c','copy','-bsf:v','vp9_raw_reorder,setts=dts=0:pts=PTS']
  data=run(cmd+['-f','data','pipe:1'],wire);rows=run(cmd+['-f','framecrc','pipe:1'],wire).decode().splitlines();expected=[];at=0
  for l in rows:
   if l.startswith('#'):continue
   f=l.split(',');ts=int(f[2]);k=int(f[4]);v=data[at:at+k];at+=k;expected.append((ts,v,int('F=0x0' not in l)))
  assert at==len(data) and [i for i,v,k in expected if len(v)==2 and v[0]&8]==shown
  got=read_records(run([a.candidate,'vp9-raw-reorder82'],records(seq)));assert got==expected
  before=decode(w,h,list(enumerate(p0)));after=decode(w,h,[(i,v)for i,v,k in got])
  assert before==after and len(after)==w*h*3//2*n
  cases.append([w,h,n,style,shown,len(seq),len(got),sha(data),sha(after)]);saved.append(seq)
seq=saved[0];first=tuple(seq[0]);hidden=tuple(seq[1]);visible=tuple(seq[2]);good=records(seq)
# Modify hidden refresh mask bits (profile0, hidden intra=0 reset context 2).
def hidden_mask(v,mask):
 b=bytearray(v);start=9+(0 if b[0]&1 else 2)
 for i in range(8):
  k=start+i;b[k//8]=(b[k//8]&~(1<<(7-k%8)))|(((mask>>(7-i))&1)<<(7-k%8))
 return bytes(b)
for label,wire in [('empty',b''),('truncated',good[:-1]),('first-P',records([visible])),('superframe',records([first,(1,hidden[1]+visible[1]+b'\xc1'+bytes([len(hidden[1]),len(visible[1])])+b'\xc1',0)])),('show-existing-input',records([first,(1,b'\x88',0)])),('shown-future',records([first,(2,visible[1],0)])),('hidden-past',records([first,(0,hidden[1],0)])),('hidden-too-far',records([first,(20,hidden[1],0)])),('double-hidden',records([first,hidden,(4,hidden[1],0)])),('missing-display',records([first,hidden])),('hidden-no-refresh',records([first,(hidden[0],hidden_mask(hidden[1],0),0)])),('hidden-multiple-slots',records([first,(hidden[0],hidden_mask(hidden[1],3),0)])),('overwritten-slot',records([first,(hidden[0],hidden_mask(hidden[1],1),0),visible]))]:
 r=subprocess.run([a.candidate,'vp9-raw-reorder82'],input=wire,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append(label)
print(json.dumps(dict(profile='VP9 Profile0 raw hidden future-PTS single pending ALTREF, one refreshed slot, contiguous shown ticks, two-byte show-existing insertion at intended PTS; no superframes or slot overwrite / incoming show-existing',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
