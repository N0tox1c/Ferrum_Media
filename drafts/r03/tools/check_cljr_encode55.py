"""CLJR independent nearest reconstruction encoder, exact crossread and error envelope."""
import argparse,hashlib,json,random,struct,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
def run(c,b=None,ok=True):
 r=subprocess.run(c,input=b,capture_output=True,timeout=60)
 if ok:assert not r.returncode,(c,r.stderr[:1000])
 else:assert r.returncode and not r.stdout,(c,r.returncode)
 return r.stdout
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
def avi(w,h,fmt,packet):
 tag={'y41p':b'Y41P','cljr':b'CLJR'}[fmt]
 def ck(t,b):return t+struct.pack('<I',len(b))+b+b'\0'*(len(b)%2)
 def ls(t,b):return ck(b'LIST',t+b)
 avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(packet),w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',tag,0,0,0,0,1,25,0,1,len(packet),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,12,tag,len(packet),0,0,0,0)
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',packet)))
def cmd(action,fmt,w,h,pix='yuv411p'):return [a.candidate,'video-'+action,fmt,pix,str(w),str(h)]
common=[a.ffmpeg,'-nostdin','-v','error','-xerror']


# Independent exhaustive nearest-code reference, lower code on ties.
yv=[(q<<3)|(q>>2) for q in range(32)];cv=[q<<2 for q in range(64)]
yc=[min(range(32),key=lambda q:(abs(x-yv[q]),q)) for x in range(256)]
cc=[min(range(64),key=lambda q:(abs(x-cv[q]),q)) for x in range(256)]
def nearest(raw,n):
 q=[yc[x] for x in raw[:n]];u=[cc[x] for x in raw[n:n+n//4]];v=[cc[x] for x in raw[n+n//4:]]
 payload=b''.join(struct.pack('>I',sum(q[4*i+k]<<(12+5*k) for k in range(4))|(u[i]<<6)|v[i]) for i in range(n//4))
 return payload,bytes([yv[x] for x in q]+[cv[x] for x in u+v])
def score(a,b):return sum((int(x)-int(y))**2 for x,y in zip(a,b))
cases=[];reject=[]
for w,h in [(4,1),(8,7),(12,2),(64,3),(1024,1),(1920,3),(320,240)]:
 for pat in ('gradient','noise','ends','all-codes'):
  n=w*h;r=random.Random(55000+w+h)
  raw=bytes((i*53+7)%256 if pat=='gradient' else [0,1,254,255][i%4] if pat=='ends' else i%256 if pat=='all-codes' else r.randrange(256) for i in range(n*3//2))
  packet,target=nearest(raw,n)
  got=run(cmd('encode','cljr',w,h),raw)
  assert got==packet==run(cmd('encode','cljr',w,h),raw)
  assert run(cmd('decode','cljr',w,h),got)==target
  env=avi(w,h,'cljr',packet)
  probes=json.loads(run([a.ffprobe,'-v','error','-show_streams','-of','json','pipe:'],env))['streams'][0]
  assert (probes['codec_name'],probes['pix_fmt'],probes['width'],probes['height'])==('cljr','yuv411p',w,h)
  assert run(common+['-i','pipe:','-frames:v','1','-pix_fmt','yuv411p','-f','rawvideo','pipe:'],env)==target
  ref=run(common+['-f','rawvideo','-s',f'{w}x{h}','-pix_fmt','yuv411p','-i','pipe:','-frames:v','1','-c:v','cljr','-f','rawvideo','pipe:'],raw)
  refraw=run(common+['-i','pipe:','-frames:v','1','-pix_fmt','yuv411p','-f','rawvideo','pipe:'],avi(w,h,'cljr',ref))
  assert len(refraw)==len(raw)==len(target)
  assert run(cmd('decode','cljr',w,h),ref)==refraw
  # The nearest-code encoder necessarily cannot exceed squared-error
  # versus FFmpeg's dithered encoder when measured on the same samples.
  ours=score(raw,target);up=score(raw,refraw);assert ours<=up
  assert max(abs(x-y)for x,y in zip(raw[:n],target[:n]))<=4
  assert max(abs(x-y)for x,y in zip(raw[n:],target[n:]))<=3
  cases.append(dict(w=w,h=h,pattern=pat,samples=len(raw),native_sse=ours,ffmpeg_sse=up,packet_sha=sha(packet),reference_packet_sha=sha(ref)))
  for reason,other in [('truncated',raw[:-1]),('trailing',raw+b'\0')]:
   run(cmd('encode','cljr',w,h),other,False);reject.append([w,h,pat,reason])
for w,h,pix in [(1,4,'yuv411p'),(0,1,'yuv411p'),(4097,1,'yuv411p'),(8,1,'yuv444p')]:
 run(cmd('encode','cljr',w,h,pix),b'',False);reject.append([w,h,pix])
# Exact inverse for all representable luma/chroma code levels, including
# clipping boundary 252 chroma. Every byte code occurs in all three planes.
w=1024;h=1;n=w*h
raw=bytes([yv[i%32] for i in range(n)]+[cv[i%64] for i in range(n//2)])
packet,target=nearest(raw,n);assert target==raw==run(cmd('decode','cljr',w,h),run(cmd('encode','cljr',w,h),raw))
assert run(common+['-i','pipe:','-frames:v','1','-pix_fmt','yuv411p','-f','rawvideo','pipe:'],avi(w,h,'cljr',packet))==raw
cases.append(dict(w=w,h=h,pattern='all representable levels',samples=len(raw),native_sse=0,packet_sha=sha(packet)))
print(json.dumps(dict(profile='CLJR native deterministic nearest reconstruction no dither encoder, YUV411P8, not FFmpeg dither bitstream parity',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,positive=len(cases),reject_count=len(reject),cases=cases,rejected=reject),indent=2))
