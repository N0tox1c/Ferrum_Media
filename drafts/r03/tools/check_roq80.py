"""FFmpeg9.1 exact independent id RoQ intra VQ D and native I-frame encoder cross-read/quality."""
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
def wrap(w,h,pkt):return struct.pack('<HIH',0x1084,0xffffffff,30)+chunk(0x1001,0,struct.pack('<HHHH',w,h,8,4))+pkt
def oracle(w,h,pkt):
 env=wrap(w,h,pkt)
 meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height,pix_fmt,color_range','-show_data_hash','SHA256','-of','json','pipe:'],env))
 st=meta['streams'][0]
 assert (st['codec_name'],st['width'],st['height'],st['pix_fmt'])==('roq',w,h,'yuvj444p') and st.get('color_range')=='pc' and meta['packets'][0]['data_hash']=='SHA256:'+sha(pkt),(st,meta['packets'],sha(pkt))
 return run([a.ffmpeg,'-v','error','-xerror','-i','pipe:','-frames:v','1','-pix_fmt','yuvj444p','-f','rawvideo','pipe:'],env)
def stream(flags):
 b=bytearray()
 for i in range(0,len(flags),8):
  group=flags[i:i+8];b.extend(struct.pack('<H',sum(f<<(14-2*j)for j,(f,d)in enumerate(group))))
  for f,d in group:b.extend(d)
 return bytes(b)
def d_fixture(w,h,mode):
 r=random.Random(w*h);n=256 if mode=='maxbook' else 17
 book=[bytes(r.randrange(256) for _ in range(6)) for i in range(n)]
 q=[bytes(r.randrange(n) for _ in range(4)) for i in range(16)]
 flags=[]
 for i in range(w*h//64):
  top=2 if mode=='large' else 3 if mode=='small' else 2+r.randrange(2)
  if top==2:flags.append((2,bytes([r.randrange(len(q))])))
  else:
   flags.append((3,b''))
   for j in range(4):
    if mode=='small' or r.randrange(2):flags.append((3,bytes(r.randrange(n) for _ in range(4))))
    else:flags.append((2,bytes([r.randrange(len(q))])))
 payload=b''.join(book)+b''.join(q)
 return chunk(0x1002,((n%256)<<8)|len(q),payload)+chunk(0x1011,0,stream(flags)),payload
def psnr(a,b):
 mse=sum((x-y)**2 for x,y in zip(a,b))/len(a)
 return 10*math.log10(255**2/mse) if mse else 100.0
cases=[];reject=0
for w,h in [(16,16),(32,16),(48,32),(160,128),(320,240)]:
 d=[a.candidate,'video-decode','roq','yuv444p',str(w),str(h)]
 e=[a.candidate,'video-encode','roq','yuv444p',str(w),str(h)]
 for mode in ('large','small','mixed','maxbook'):
  pkt,payload=d_fixture(w,h,mode);raw=oracle(w,h,pkt);assert run(d,pkt)==raw
  for bad in [pkt[:-1],pkt+b'0',chunk(0x1002,0x0101,payload)+pkt[8+len(payload):],pkt[:8+len(payload)]+chunk(0x1011,0,b'\0\0')]:
   run(d,bad,True);reject+=1
  cases.append(dict(direction='D',w=w,h=h,pattern=mode,packet=sha(pkt),raw=sha(raw)))
 for mode in ('solid','ramp','blocks','noise'):
  r=random.Random(w*h);n=w*h
  if mode=='solid':raw=bytes([19])*n+bytes([120])*n+bytes([140])*n
  elif mode=='ramp':raw=bytes((x+y)%256 for y in range(h) for x in range(w))+bytes([112])*n+bytes([145])*n
  elif mode=='blocks':raw=b''.join(bytes(((x//4)*29+(y//4)*31+plane*17)%256 for y in range(h) for x in range(w))for plane in range(3))
  else:raw=bytes(r.randrange(256) for _ in range(n*3))
  pkt=run(e,raw);decoded=oracle(w,h,pkt)
  assert len(decoded)==len(raw) and run(d,pkt)==decoded and run(e,raw)==pkt
  quality=psnr(raw,decoded)
  assert quality>=dict(solid=100,ramp=100,blocks=100,noise=12.5)[mode],(w,h,mode,quality)
  run(e,raw[:-1],True);reject+=1
  cases.append(dict(direction='E',w=w,h=h,pattern=mode,psnr=quality,packet=sha(pkt),raw=sha(decoded)))
for fmt,w,h in [('yuv420p',16,16),('yuv444p',15,16),('yuv444p',16,15)]:
 for action in ('video-decode','video-encode'):
  run([a.candidate,action,'roq',fmt,str(w),str(h)],b'',True);reject+=1
print(json.dumps(dict(profile='id RoQ independent full 2x2/4x4 codebook VQ D and direct 2x2 native I-frame VQ E (crossread), YUV444P8; no motion/skip/continuation',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
