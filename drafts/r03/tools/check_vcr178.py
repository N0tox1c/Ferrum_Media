"""FFmpeg9.1 exact ATI VCR1 YUV410P8 delta reconstruction."""
import argparse,hashlib,json,random,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for v in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+v,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
def run(cmd,b=b'',reject=False):
 r=subprocess.run(cmd,input=b,capture_output=True,timeout=60)
 assert ((r.returncode!=0 and not r.stdout) if reject else r.returncode==0),(cmd,r.stderr[:450])
 return r.stdout
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
for v,t in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((t+' version 9.1 ').encode())
def avi(w,h,p):
 def ck(t,b):return t+struct.pack('<I',len(b))+b+b'\0'*(len(b)%2)
 def ls(t,b):return ck(b'LIST',t+b)
 tag=b'VCR1';avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(p),w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',tag,0,0,0,0,1,25,0,1,len(p),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,12,tag,0,0,0,0,0)
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',p)))
def fixture(w,h,pattern):
 r=random.Random(w*h);table=[r.randrange(-128,128) if pattern=='noise' else (i-8)*17 if pattern=='wrap' else 0 if pattern=='zero' else i for i in range(16)]
 # Signed table words, including negative values; all operations modulo 256.
 wire=bytearray(struct.pack('<16h',*table));luma=bytearray();u=bytearray();v=bytearray()
 for y0 in range(0,h,4):
  seeds=[r.randrange(256) for _ in range(4)];wire.extend(seeds)
  for dy,seed in enumerate(seeds):
   nibbles=[r.randrange(16) if pattern=='noise' else (i+dy*5+y0)%16 for i in range(w)]
   x=seed;luma.append(x)
   for c in nibbles[1:]:x=(x+table[c])%256;luma.append(x)
   codes=[nibbles[i]|(nibbles[i+1]<<4) for i in range(0,w,2)]
   if dy==0:
    for i in range(0,len(codes),2):
     cb=r.randrange(256);cr=r.randrange(256);u.append(cb);v.append(cr)
     wire.extend([codes[i+1],cr,codes[i],cb])
   else:
    for i in range(0,len(codes),4):wire.extend([codes[i+2],codes[i+3],codes[i],codes[i+1]])
 return bytes(wire),bytes(luma+u+v)
cases=[];reject=0
for w,h in [(8,4),(16,8),(24,12),(64,4),(320,240),(720,480)]:
 for pat in ('zero','ramp','wrap','noise'):
  pkt,expected=fixture(w,h,pat);env=avi(w,h,pkt)
  meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height,pix_fmt','-show_data_hash','SHA256','-of','json','pipe:'],env))
  st=meta['streams'][0]
  assert (st['codec_name'],st['width'],st['height'],st['pix_fmt'])==('vcr1',w,h,'yuv410p') and meta['packets'][0]['data_hash']=='SHA256:'+sha(pkt)
  raw=run([a.ffmpeg,'-v','error','-xerror','-i','pipe:','-frames:v','1','-pix_fmt','yuv410p','-f','rawvideo','pipe:'],env)
  assert raw==expected
  cmd=[a.candidate,'video-decode','vcr1','yuv410p',str(w),str(h)]
  assert run(cmd,pkt)==raw
  for bad in [pkt[:-1],pkt+b'0',bytes(32)]:
   run(cmd,bad,True);reject+=1
  for fmt,ww,hh in [('yuv420p',w,h),('yuv410p',w-1,h),('yuv410p',w,h-1)]:
   run([a.candidate,'video-decode','vcr1',fmt,str(ww),str(hh)],pkt,True);reject+=1
  # The appended native rawvideo layout must preserve all three tight planes.
  for action in ('video-decode','video-encode'):
   assert run([a.candidate,action,'rawvideo','yuv410p',str(w),str(h)],raw)==raw
  cases.append(dict(w=w,h=h,pattern=pat,packet=sha(pkt),raw=sha(raw)))
print(json.dumps(dict(profile='ATI VCR1 independent YUV410P8 modulo-256 delta table and four-line groups; exact packet geometry, rawvideo layout regression',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
