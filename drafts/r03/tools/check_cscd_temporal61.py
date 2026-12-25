"""FFmpeg9.1 independently authored LZO1X CamStudio BGR24 key/delta AVI sequences."""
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
def ext(x):assert x>0;return b'\0'*((x-1)//255)+bytes([(x-1)%255+1])
def lit(b):
 n=len(b);assert n>=4
 return (bytes([17+n]) if n<=238 else b'\0'+ext(n-18))+b
def repeated(seed,n):
 k=n-len(seed);assert k>=3
 op=(bytes([32+k-2]) if k<=33 else b'\x20'+ext(k-33))+struct.pack('<H',(len(seed)-1)<<2)
 return lit(seed)+op
def envelope(ps):return b''.join(bytes([key])+struct.pack('>I',len(p))+p for key,p in ps)
cases=[];reject=0
for w,h in [(1,1),(5,3),(16,16),(31,19),(160,120),(1920,1080)]:
 for pattern in ('noise','overlap'):
  stride=(3*w+3)//4*4;n=stride*h;r=random.Random(w+h);old=None;frames=[];ps=[]
  for i in range(10):
   key=i in (0,5)
   if i in (2,6):res=bytes(n)
   elif pattern=='overlap':res=(bytes([255,1,128,127])*((n+3)//4))[:n]
   else:res=r.randbytes(n)
   body=repeated(res[:4],n) if (pattern=='overlap' or i in (2,6)) and n>=8 else lit(res)
   pkt=bytes([int(key),0])+body+b'\x11\0\0'
   coded= b''.join(res[y*stride:y*stride+3*w] for y in range(h-1,-1,-1))
   raw=coded if key else bytes((x+y)&255 for x,y in zip(coded,old));old=raw
   frames.append(raw);ps.append((key,pkt))
  env=avi(w,h,[p for _,p in ps]);probe=json.loads(run([a.ffprobe,'-v','error','-show_streams','-show_packets','-of','json','pipe:'],env))
  st=probe['streams'][0];assert(st['codec_name'],st['pix_fmt'],st['width'],st['height'])==('cscd','bgr24',w,h)
  assert len(probe['packets'])==10
  raw=b''.join(frames);coded=envelope(ps);cmd=[a.candidate,'cscd-temporal-decode61',str(w),str(h)]
  assert run([a.ffmpeg,'-v','error','-xerror','-i','pipe:','-pix_fmt','bgr24','-f','rawvideo','-'],env)==raw
  assert run(cmd,coded)==raw,(w,h,pattern)
  first,second=ps[:2]
  for bad in (b'',envelope([second]),envelope([(False,first[1])]),envelope([first,(True,second[1])]),coded[:-1],coded+b'\0',envelope([first,(False,second[1]+b'\0')]),envelope([first,(False,b'\x02'+second[1][1:])])):
   run(cmd,bad,False);reject+=1
  cases.append(dict(width=w,height=h,pattern=pattern,frames=10,keyframes=2,packet_sha=sha(coded),raw_sha=sha(raw)))
print(json.dumps(dict(profile='CSCD LZO1X BGR24 temporal wrapping addition',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
