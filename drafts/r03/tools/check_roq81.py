"""FFmpeg9.1 temporal RoQ exact stream decoding and native motion/skip encoding."""
import argparse,hashlib,json,math,random,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for v in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+v,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
def run(cmd,b=b'',reject=False):
 r=subprocess.run(cmd,input=b,capture_output=True,timeout=90)
 assert ((r.returncode!=0 and not r.stdout) if reject else r.returncode==0),(cmd,r.stderr[:450])
 return r.stdout
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
for v,t in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((t+' version 9.1 ').encode())
def chunk(t,arg,b):return struct.pack('<HIH',t,len(b),arg)+b
def wrap(w,h,pkts):return struct.pack('<HIH',0x1084,0xffffffff,30)+chunk(0x1001,0,struct.pack('<HHHH',w,h,8,4))+b''.join(pkts)
def pack(pkts):return b''.join(struct.pack('<I',len(b))+b for b in pkts)
def unpack(b):
 out=[]
 while b:
  assert len(b)>=4
  n=struct.unpack_from('<I',b)[0];assert 0<n<=len(b)-4
  out.append(b[4:4+n]);b=b[4+n:]
 return out
def oracle(w,h,pkts):
 env=wrap(w,h,pkts)
 meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height,pix_fmt,color_range','-show_data_hash','SHA256','-of','json','pipe:'],env))
 st=meta['streams'][0]
 assert (st['codec_name'],st['width'],st['height'],st['pix_fmt'])==('roq',w,h,'yuvj444p') and st.get('color_range')=='pc'
 assert [x['data_hash'] for x in meta['packets']]==['SHA256:'+sha(pkt) for pkt in pkts]
 out=run([a.ffmpeg,'-v','error','-xerror','-i','pipe:','-pix_fmt','yuvj444p','-f','rawvideo','pipe:'],env)
 assert len(out)==len(pkts)*w*h*3
 return out
def stream(flags):
 b=bytearray()
 for i in range(0,len(flags),8):
  group=flags[i:i+8];b.extend(struct.pack('<H',sum(f<<(14-2*j)for j,(f,d)in enumerate(group))))
  for f,d in group:b.extend(d)
 return bytes(b)
def blocks(w,h):
 for my in range(0,h,16):
  for mx in range(0,w,16):
   for y in range(my,my+16,8):
    for x in range(mx,mx+16,8):yield x,y
def base(w,h,r):
 book=bytes(r.randrange(256) for _ in range(16*6))
 q=bytes(r.randrange(16) for _ in range(16*4))
 flags=[(2,bytes([r.randrange(16)])) for _ in blocks(w,h)]
 return chunk(0x1002,0x1010,book+q)+chunk(0x1011,0,stream(flags))
def mv(w,h,x,y,dim,r,mx,my):
 dx=r.choice(list(range(max(-4,-x),min(4,w-x-dim)+1)))
 dy=r.choice(list(range(max(-4,-y),min(4,h-y-dim)+1)))
 return bytes([((8-dx-mx)<<4)|(8-dy-my)])
def foreign(w,h,n,seed):
 r=random.Random(seed);pkts=[]
 for i in range(n):
  if i%8==0:pkts.append(base(w,h,r));continue
  # Alternate no update and partial prefix update of cells, then use old q vectors.
  cb=chunk(0x1002,0x0300,bytes(r.randrange(256) for _ in range(18))) if i%3==0 else b''
  flags=[];mx,my=(1,-2) if i%2 else (-2,1)
  for j,(x,y) in enumerate(blocks(w,h)):
   mode=(i+j)%4
   if mode==0:flags.append((0,b''))
   elif mode==1:flags.append((1,mv(w,h,x,y,8,r,mx,my)))
   elif mode==2:flags.append((2,bytes([r.randrange(16)])))
   else:
    flags.append((3,b''))
    for k in range(4):
     sx=x+4*(k%2);sy=y+4*(k//2);m=(i+j+k)%4
     flags.append((m,b'' if m==0 else mv(w,h,sx,sy,4,r,mx,my) if m==1 else bytes([r.randrange(16)]) if m==2 else bytes(r.randrange(16) for _ in range(4))))
  pkts.append(cb+chunk(0x1011,((mx%256)<<8)|(my%256),stream(flags)))
 return pkts
def coded_modes(pkt,w,h):
 if pkt.startswith(b'\x02\x10'):pkt=pkt[8+struct.unpack_from('<I',pkt,2)[0]:]
 assert pkt.startswith(b'\x11\x10')
 p=8;flags=0;left=0;out=[]
 def get():
  nonlocal p,flags,left
  if left==0:flags=struct.unpack_from('<H',pkt,p)[0];p+=2;left=8
  left-=1;return flags>>(left*2)&3
 for _ in blocks(w,h):
  m=get();out.append(m)
  if m in (1,2):p+=1
  if m==3:
   for _ in range(4):
    k=get();out.append(k);p+=0 if k==0 else 1 if k!=3 else 4
 assert p==len(pkt)
 return out
cases=[];reject=0
for w,h in [(16,16),(32,16),(48,32),(160,128),(256,256)]:
 for n in (2,7,10):
  d=[a.candidate,'roq-temporal-decode81',str(w),str(h),str(n)]
  for seed in range(2):
   pkts=foreign(w,h,n,seed);raw=oracle(w,h,pkts);assert run(d,pack(pkts))==raw,(w,h,n,seed)
   for invalid in [pack(pkts)[:-1],pack(pkts)+b'x',pack(pkts[1:]),pack([chunk(0x1011,0,stream([(0,b'') for _ in blocks(w,h)]))]+pkts[1:]),pack([pkts[0],chunk(0x1011,0,stream([(1,b'\xff') for _ in blocks(w,h)]))]+pkts[2:]),pack([pkts[0],chunk(0x1002,0x0100,b'12345')+pkts[1]]+pkts[2:])]:
    run(d,invalid,True);reject+=1
   cases.append(dict(direction='D',w=w,h=h,n=n,seed=seed,packet=sha(pack(pkts)),raw=sha(raw)))
 # Structured exact source shifted by two pixels; repeatedly alternate prior and two-back.
 n=10;d=[a.candidate,'roq-temporal-decode81',str(w),str(h),str(n)];e=[a.candidate,'roq-temporal-encode81',str(w),str(h),str(n)]
 for kind in ('static','shift','alternate'):
  raw=b''.join(b''.join(bytes(((x+(0 if kind=='static' else (i%2)*2 if kind=='alternate' else i*2)+y*3+plane*17)%64)*2 if plane==0 else (93+plane*31) for y in range(h) for x in range(w))for plane in range(3))for i in range(n))
  pkt=run(e,raw);pkts=unpack(pkt);assert len(pkts)==n
  dec=oracle(w,h,pkts);assert run(d,pkt)==dec==raw,(w,h,kind)
  assert run(e,raw)==pkt
  modes=sum((coded_modes(x,w,h) for x in pkts),[])
  assert 0 in modes if kind=='static' else 1 in modes,(w,h,kind,modes)
  assert len(pkts[1])<len(pkts[0]) or kind=='shift'
  run(e,raw[:-1],True);reject+=1
  cases.append(dict(direction='E',w=w,h=h,n=n,pattern=kind,motion=modes.count(1),skip=modes.count(0),packet=sha(pkt),raw=sha(dec)))
# Independently encoded actual FFmpeg temporal streams (not hand-built packets).
for w,h in [(32,32),(64,64),(128,64)]:
 n=7
 raw=b''.join(b''.join(bytes(((x+i*2+y*3+plane*17)%64)*2 if plane==0 else (93+plane*31) for y in range(h) for x in range(w))for plane in range(3))for i in range(n))
 env=run([a.ffmpeg,'-v','error','-xerror','-f','rawvideo','-pix_fmt','yuvj444p','-s',f'{w}x{h}','-r','30','-i','pipe:','-c:v','roqvideo','-f','roq','pipe:'],raw)
 b=env[8:];pkts=[];p=b''
 while b:
  t,l,arg=struct.unpack_from('<HIH',b)
  assert len(b)>=8+l
  q=b[:8+l];b=b[8+l:]
  if t==0x1001:continue
  assert t in (0x1002,0x1011)
  p+=q
  if t==0x1011:pkts.append(p);p=b''
 assert len(pkts)==n and not p
 modes=sum((coded_modes(x,w,h) for x in pkts),[])
 assert 1 in modes or 0 in modes
 decoded=oracle(w,h,pkts);d=[a.candidate,'roq-temporal-decode81',str(w),str(h),str(n)]
 assert run(d,pack(pkts))==decoded
 cases.append(dict(direction='D-foreign-encoder',w=w,h=h,n=n,motion=modes.count(1),skip=modes.count(0),packet=sha(pack(pkts)),raw=sha(decoded)))
for w,h,n in [(0,16,2),(15,16,2),(16,15,2),(272,16,2),(16,16,0),(16,16,33)]:
 for action in ('roq-temporal-encode81','roq-temporal-decode81'):
  run([a.candidate,action,str(w),str(h),str(n)],b'',True);reject+=1
print(json.dumps(dict(profile='id RoQ sequential YUV444P8 full-range 30fps; bounded codebook updates and MOT/FCC 8x8/4x4 D; exact-match MOT/FCC 8x8 + VQ E, periodic intra refresh',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
