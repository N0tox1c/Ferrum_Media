"""FFmpeg9.1 cross-decode actual native LZO1X CamStudio BGR24 key/delta sequences. Native-only encoder."""
import argparse,hashlib,json,random,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for v in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+v,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
def run(cmd,b=None,ok=True):
 r=subprocess.run(cmd,input=b,capture_output=True,timeout=60)
 assert ((r.returncode==0) if ok else (r.returncode!=0 and not r.stdout)),(cmd,r.returncode,r.stderr[:450])
 return r.stdout
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
for v,t in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((t+' version 9.1 ').encode())
def avi(w,h,ps):
 def ck(t,b):return t+struct.pack('<I',len(b))+b+b'\0'*(len(b)%2)
 def ls(t,b):return ck(b'LIST',t+b)
 tag=b'CSCD';avih=struct.pack('<14I',40000,0,0,0,len(ps),0,1,max(map(len,ps)),w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',tag,0,0,0,0,1,25,0,len(ps),max(map(len,ps)),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,24,tag,0,0,0,0,0)
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',b''.join(ck(b'00dc',p)for p in ps)))
def split(b):
 out=[]
 while b:
  assert len(b)>=5
  flag=b[0];n=int.from_bytes(b[1:5],'big');assert flag in (0,1) and 7<=n<=len(b)-5
  out.append((flag,b[5:5+n]));b=b[5+n:]
 return out
cases=[];reject=0
for w,h in [(1,1),(5,3),(16,16),(31,19),(160,120),(1920,1080)]:
 for pattern in ('noise','screen'):
  n=3*w*h;r=random.Random(w+h);frames=[]
  source=bytearray(r.randbytes(n) if pattern=='noise' else (bytes([55,23,200])*w*h))
  for i in range(10):
   if i in (0,8):source[:]=r.randbytes(n) if pattern=='noise' else bytes([i,255-i,128])*w*h
   elif i in (1,4,7):
    for x in (0,w//2,w-1):
     j=(i%h*w+x)*3;source[j:j+3]=bytes([255,0,1])
   elif i in (3,6):
    if pattern=='noise':source[:]=r.randbytes(n)
    else:
     for y in range(h):source[(y*w+w//3)*3:(y*w+w//3)*3+3]=bytes([i,255-i,127])
   frames.append(bytes(source))
  raw=b''.join(frames);cmd=[a.candidate,'cscd-temporal-encode62',str(w),str(h)]
  coded=run(cmd,raw);packets=split(coded);assert len(packets)==10 and [i for i,(k,p) in enumerate(packets) if k]==[0,8]
  assert all(p[:2]==bytes([k,0]) for k,p in packets)
  if n>100:
   assert len(packets[2][1])<n//4 and len(packets[5][1])<n//4
   if pattern=='screen':assert len(coded)<len(raw)//4
  env=avi(w,h,[p for _,p in packets]);probe=json.loads(run([a.ffprobe,'-v','error','-show_streams','-show_packets','-of','json','pipe:'],env))
  st=probe['streams'][0];assert(st['codec_name'],st['pix_fmt'],st['width'],st['height'])==('cscd','bgr24',w,h)
  assert len(probe['packets'])==10
  assert run([a.ffmpeg,'-v','error','-xerror','-i','pipe:','-pix_fmt','bgr24','-f','rawvideo','-'],env)==raw
  assert run([a.candidate,'cscd-temporal-decode61',str(w),str(h)],coded)==raw
  for bad in (b'',raw[:-1],raw+b'\0'):
   run(cmd,bad,False);reject+=1
  cases.append(dict(width=w,height=h,pattern=pattern,frames=10,keyframes=2,packet_sha=sha(coded),raw_sha=sha(raw),coded_bytes=len(coded),raw_bytes=len(raw)))
for w,h in [(0,1),(4097,1),(4,0)]:
 run([a.candidate,'cscd-temporal-encode62',str(w),str(h)],b'',False);reject+=1
print(json.dumps(dict(profile='CSCD LZO1X BGR24 temporal native-only E, fixed GOP8',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
