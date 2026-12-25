#!/usr/bin/env python3
"""Authored Shorten v2 streams, exact independent FFmpeg9.1 PCM comparison."""
import argparse,random,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

class Bits:
 def __init__(self):self.words=[];self.tail=0;self.held=0
 def put(self,v,n):
  need(0<=v<(1<<n) if n else v==0,'bit value')
  self.tail=(self.tail<<n)|v;self.held+=n
  while self.held>=8:
   self.held-=8;self.words.append(self.tail>>self.held&255);self.tail&=(1<<self.held)-1
 def u(self,v,k):
  q=v>>k;self.put(0,q);self.put(1,1);self.put(v&((1<<k)-1),k)
 def s(self,v,k):self.u(v*2 if v>=0 else -2*v-1,k+1)
 def lng(self,v):
  n=v.bit_length();self.u(n,2);self.u(v,n)
 def end(self,stop=1):
  self.put(stop,1);self.put(0,(-self.held-len(self.words)*8)%32);need(self.held==0,'word align')
  return b'ajkg\x02'+bytes(self.words)

def header(rate,ch,n):
 data=n*ch*2
 return b'RIFF'+struct.pack('<I',36+data)+b'WAVEfmt '+struct.pack('<IHHIIHH',16,1,ch,rate,rate*ch*2,ch*2,16)+b'data'+struct.pack('<I',data)

def start(rate,ch,n,bs,means,lpc,ftype=5,skipped=0,header_override=None):
 w=Bits()
 for x in [ftype,ch,bs,lpc,means,skipped]:w.lng(x)
 h=header_override if header_override is not None else header(rate,ch,n)
 w.u(9,2);w.u(len(h),5)
 for x in h:w.u(x,8)
 return w

def truncdiv(x,y):return x//y if x>=0 else -((-x)//y)

def stream(rate,ch,blocks,means,lpc,rng,pattern):
 # blocks: list of (size, shift, command tuple for lanes)
 n=sum(b[0] for b in blocks);w=start(rate,ch,n,blocks[0][0],means,lpc)
 hist=[[0]*max(lpc,3) for _ in range(ch)];avg=[[0]*means for _ in range(ch)]
 output=[];oldbs=blocks[0][0];oldshift=0
 for bs,shift,cmds in blocks:
  if bs!=oldbs:w.u(5,2);w.lng(bs);oldbs=bs
  if shift!=oldshift:w.u(6,2);w.u(shift,2);oldshift=shift
  lanes=[]
  for c,cmd in enumerate(cmds):
   coeff=[] if cmd!=7 else [rng.randint(-64,64) for _ in range(lpc)]
   m=truncdiv(sum(avg[c])+means//2,means)>>shift if means else 0
   raw=[];res=[]
   for j in range(bs):
    if cmd==8:v=0
    elif pattern=='extrema':v=rng.choice([-32768>>shift,32767>>shift,0,1,-1])
    elif pattern=='nearconstant':v=(1000+c*111+j%3)//(1<<shift)
    else:v=rng.randrange(-1000,1001)//(1<<shift)
    x,y,z=hist[c][-1],hist[c][-2],hist[c][-3]
    pred=(32+sum(q*(hist[c][-1-i]-m) for i,q in enumerate(coeff)))//32+m if cmd==7 else [m,x,2*x-y,3*(x-y)+z][cmd] if cmd<4 else 0
    res.append(v-pred);hist[c].append(v);hist[c].pop(0);raw.append(v)
   w.u(cmd,2)
   if cmd!=8:
    # Vary Rice parameters with signal magnitude; positive and negative
    # residuals are encoded independently from the native decoder.
    k=max(0,max(abs(x) for x in res).bit_length()-rng.randrange(1,5));w.u(k,3)
    if cmd==7:
     w.u(len(coeff),2)
     for x in coeff:w.s(x,5)
    for x in res:w.s(x,k)
   if means:
    avg[c].append(truncdiv(sum(raw)+bs//2,bs)<<shift);avg[c].pop(0)
   lanes.append([v<<shift for v in raw])
  output.extend(v for frame in zip(*lanes) for v in frame)
 w.u(4,2)
 return w.end(),struct.pack('<%dh'%len(output),*output)

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 for rate in [8000,16000,22050,32000,44100,48000,96000]:
  for ch in [1,2]:
   for shape,means,lpc,pattern in [('fixed',0,0,'extrema'),('means',4,0,'nearconstant'),('lpc',4,8,'random'),('shifts',8,3,'random'),('bound',1,0,'random')]:
    rng=random.Random(13790+rate+ch+means+lpc)
    if shape=='bound':blocks=[(2048,0,tuple([i%4]*ch)) for i in range(8)]
    elif shape=='fixed':blocks=[(64,0,tuple((i+c)%4 for c in range(ch))) for i in range(4)]+[(32,0,(8,)*ch)]
    elif shape=='means':blocks=[(97,0,tuple((i+c)%4 for c in range(ch))) for i in range(9)]+[(17,0,(0,)*ch)]
    elif shape=='lpc':blocks=[(64,0,tuple(7 if (i+c)%2 else (i+c)%4 for c in range(ch))) for i in range(8)]+[(16,0,(7,)*ch)]
    else:blocks=[(64,shift,tuple(7 if (i+c)%3==0 else (i+c)%4 for c in range(ch))) for i,shift in enumerate([0,2,4,1,0,3])]+[(31,4,(8,)*ch),(8,0,(0,)*ch)]
    data,expect=stream(rate,ch,blocks,means,lpc,rng,pattern)
    doc=json.loads(run([fp,'-v','error','-f','shn','-show_packets','-show_streams','-show_data','-of','json','pipe:0'],data))
    s=doc['streams'][0]
    need(s['codec_name']=='shorten' and int(s['sample_rate'])==rate and s['channels']==ch and s['sample_fmt']=='s16p','oracle stream identity')
    need(b''.join(hexdump(q['data']) for q in doc['packets'])==data,'oracle packet concatenation')
    ref=run([ff,'-v','error','-xerror','-f','shn','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],data)
    need(ref==expect,f'authored expected PCM mismatch {ch=} {rate=} {shape=}')
    native=run([fm,'shorten-decode88',rate,ch,-17],data)
    need(native==ref,'native Shorten mismatch')
    cases.append(dict(rate=rate,channels=ch,shape=shape,means=means,max_order=lpc,blocks=len(blocks),packets=len(doc['packets']),scalar_samples=len(ref)//2,wire_sha=sha(data),pcm_sha=sha(ref)))
 base,_=stream(44100,1,[(16,0,(0,))],0,0,random.Random(1),'random')
 bad=[('empty',44100,1,0,b''),('magic',44100,1,0,b'bad!'+base[4:]),('version',44100,1,0,base[:4]+b'\x01'+base[5:]),
      ('truncated-word',44100,1,0,base[:-1]),('truncated-stream',44100,1,0,base[:-4]),('trailing-word',44100,1,0,base+b'\0'*4),
      ('rate',48000,1,0,base),('channels',44100,2,0,base),('clock-overflow',44100,1,2**63-2,base),('oversize',44100,1,0,bytes(128*1024+1))]
 def malformed(label,emit,ch=1,**kwargs):
  w=start(44100,ch,16,16,kwargs.pop('means',0),kwargs.pop('lpc',0),**kwargs);emit(w);w.u(4,2)
  bad.append((label,44100,ch,0,w.end()))
 malformed('type',lambda w:None,ftype=3)
 malformed('means',lambda w:None,means=9)
 malformed('skipped',lambda w:None,skipped=1)
 malformed('early-quit',lambda w:None)
 malformed('blocksize-increase',lambda w:(w.u(5,2),w.lng(17)))
 malformed('blocksize-too-small',lambda w:(w.u(5,2),w.lng(2)))
 malformed('shift-too-large',lambda w:(w.u(6,2),w.u(16,2)))
 malformed('unknown-command',lambda w:w.u(10,2))
 malformed('lpc-order-zero',lambda w:(w.u(7,2),w.u(0,3),w.u(0,2)),lpc=3)
 malformed('lpc-order-high',lambda w:(w.u(7,2),w.u(0,3),w.u(4,2)),lpc=3)
 malformed('overflow-pcm',lambda w:(w.u(0,2),w.u(15,3),w.s(40000,15)))
 malformed('incomplete-lanes',lambda w:w.u(8,2),ch=2)
 malformed('mid-lane-shift',lambda w:(w.u(8,2),w.u(6,2),w.u(1,2)),ch=2)
 malformed('extra-verbatim',lambda w:w.u(9,2))
 malformed('count-overrun',lambda w:(w.u(8,2),w.u(8,2)))
 w=start(44100,1,16,16,0,0);w.u(8,2);w.u(4,2);bad.append(('invalid-stop',44100,1,0,w.end(0)))
 for label,rate,ch,t,data in bad:
  res=subprocess.run([fm,'shorten-decode88',str(rate),str(ch),str(t)],input=data,capture_output=True,timeout=60)
  need(res.returncode!=0 and not res.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='Shorten v2 complete self-contained PCM16LE stream, mono/stereo, fixed and bounded QLPC predictors, running means, whole-round shift/block-size, canonical WAVE header; no arbitrary metadata, streaming, seek, other PCM types or encoder.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
