"""Persistent ZMBV BGRX temporal profile using supplemental signed FFmpeg9.1 oracle."""
import argparse,hashlib,json,random,struct,subprocess,tempfile,zlib
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
def run(c,b=None,ok=True):
 r=subprocess.run(c,input=b,capture_output=True,timeout=180)
 if ok:assert r.returncode==0,(c,r.stderr.decode(errors='replace'))
 else:assert r.returncode and not r.stdout,(c,r.returncode)
 return r.stdout
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
def wrap(w,h,packets):
 def ck(t,b):return t+struct.pack('<I',len(b))+b+(bytes(1) if len(b)%2 else b'')
 def ls(t,b):return ck(b'LIST',t+b)
 maxsize=max(map(len,packets));n=len(packets)
 avih=struct.pack('<14I',40000,0,0,0,n,0,1,maxsize,w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',b'ZMBV',0,0,0,0,1,25,0,n,maxsize,0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,32,b'ZMBV',w*h*4,0,0,0,0)
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',b''.join(ck(b'00dc',b)for b in packets)))
def records(packets):return b''.join(struct.pack('<I',len(p))+p for p in packets)
def unrecords(b):
 out=[]
 while b:n=struct.unpack('<I',b[:4])[0];assert n and len(b)>=4+n;out.append(b[4:4+n]);b=b[4+n:]
 return out
def stats(w,h,packets):
 blocks=w*h//256;vlen=(blocks*2+3)&~3;keys=motion=resid=0;z=None;inter_bytes=0
 for p in packets:
  if p[0]==1:
   assert p[:7]==bytes([1,0,1,1,8,16,16]);z=zlib.decompressobj();assert len(z.decompress(p[7:]))==w*h*4;keys+=1
  else:
   assert p[0]==0 and z is not None;b=z.decompress(p[1:]);assert len(b)>=vlen
   motion+=sum((b[2*k]&254)!=0 or b[2*k+1]!=0 for k in range(blocks));resid+=sum(b[2*k]&1 for k in range(blocks));inter_bytes+=len(b)
 return dict(keys=keys,motion_blocks=motion,residual_blocks=resid,inter_plain_bytes=inter_bytes)
cases=[];rejected=[]
with tempfile.TemporaryDirectory() as td:
 f=Path(td)/'sample.avi'
 for w,h,n,pattern in [(32,32,5,'still'),(80,48,13,'scroll-noise'),(64,64,10,'scroll-bars'),(128,96,12,'noise')]:
  r=random.Random(1376+w+h);base=bytes(r.randrange(256) for _ in range(w*h*3));frames=[]
  for t in range(n):
   if pattern=='still':b=base
   elif pattern=='noise':b=bytes(r.randrange(256)for _ in range(w*h*3))
   elif pattern=='scroll-noise':b=b''.join(base[(y*w+(x+t*2)%w)*3:(y*w+(x+t*2)%w)*3+3]for y in range(h)for x in range(w))
   else:b=bytes((18+((x+t*2)%w)*130//w+y*35//h+c*25)for y in range(h)for x in range(w)for c in range(3))
   frames.append(b)
  raw=b''.join(frames);wire=b''.join(raw[i:i+3]+b'\xff'for i in range(0,len(raw),3))
  run([a.ffmpeg,'-v','error','-f','rawvideo','-pix_fmt','bgr0','-s',f'{w}x{h}','-r','25','-i','pipe:0','-frames:v',str(n),'-c:v','zmbv','-threads','1','-g','8','-y',str(f)],wire)
  probes=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-of','json',str(f)]));stream=probes['streams'][0];assert stream['codec_name']=='zmbv' and (stream['width'],stream['height'])==(w,h)
  assert len(probes['packets'])==n;file=f.read_bytes();ref=[file[int(q['pos']):int(q['pos'])+int(q['size'])]for q in probes['packets']]
  dec=[a.candidate,'zmbv-temporal-decode47',str(w),str(h),str(n)];enc=[a.candidate,'zmbv-temporal-encode47',str(w),str(h),str(n)]
  oracle=run([a.ffmpeg,'-v','error','-i',str(f),'-pix_fmt','bgr24','-f','rawvideo','pipe:1'])
  assert run(dec,records(ref))==oracle==raw
  ours=unrecords(run(enc,raw));assert len(ours)==n;g=Path(td)/'native.avi';g.write_bytes(wrap(w,h,ours));ff=run([a.ffmpeg,'-v','error','-xerror','-i',str(g),'-pix_fmt','bgr24','-f','rawvideo','pipe:1'])
  assert run(dec,records(ours))==ff==raw
  rs=stats(w,h,ref);ns=stats(w,h,ours)
  if pattern=='scroll-noise':assert rs['motion_blocks']>0 and ns['motion_blocks']>0 and rs['residual_blocks']>0 and ns['residual_blocks']>0
  if pattern=='still':assert rs['residual_blocks']==0 and ns['residual_blocks']==0
  if n>8:assert ns['keys']==2
  if pattern=='scroll-noise':assert run([a.candidate,'zmbv-temporal-decode47',str(w),str(h),'13'],records(ref[:8]+ref[:5]))==b''.join(frames[:8]+frames[:5])
  # Each independently started keyframe sequence must decode identically.
  for packets in (ref,ours):
   k=next((i for i,p in enumerate(packets[1:],1)if p[0]==1),None)
   if k is not None:assert run([a.candidate,'zmbv-temporal-decode47',str(w),str(h),str(n-k)],records(packets[k:]))==b''.join(frames[k:])
  cases.append(dict(width=w,height=h,pattern=pattern,frames=n,bytes=len(raw),native_bytes=sum(map(len,ours)),reference_bytes=sum(map(len,ref)),native=ns,reference=rs))
  if pattern=='scroll-noise':
   corrupt=[ref[0],ref[1][:-1]]+ref[2:];trailing=[ref[0],ref[1]+b'\0']+ref[2:]
   for why,bs,cmd in [('no-key',records(ref[1:]),[a.candidate,'zmbv-temporal-decode47',str(w),str(h),str(n-1)]),('truncate',records(corrupt),dec),('trailing',records(trailing),dec),('packet-count',records(ref[:-1]),dec),('extra-record',records(ref)+records([ref[-1]]),dec),('bad-flags',records([ref[0],b'\x02'+ref[1][1:]]+ref[2:]),dec),('raw-short',raw[:-1],enc),('odd-geometry',records(ref),[a.candidate,'zmbv-temporal-decode47',str(w-1),str(h),str(n)])]:
    run(cmd,bs,False);rejected.append(why)
print(json.dumps(dict(profile='ZMBV BGRX v0.1 temporal 16x16, signed motion and XOR, 25Hz',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases,rejected=rejected)))
