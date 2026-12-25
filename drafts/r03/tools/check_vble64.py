"""VBLE independent technical VLE fixtures and crossdecode actual native-only E."""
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
def avi(w,h,p):
 def ck(t,b):return t+struct.pack('<I',len(b))+b+b'\0'*(len(b)%2)
 def ls(t,b):return ck(b'LIST',t+b)
 tag=b'VBLE';avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(p),w,h,0,0,0,0);strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',tag,0,0,0,0,1,25,0,1,len(p),0xffffffff,0,0,0,w,h);strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,12,tag,0,0,0,0,0)
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',p)))
def fixture(w,h,symbols):
 bits=bytearray()
 for k,v in symbols:bits.extend([0]*k+[1])
 for k,v in symbols:bits.extend((v>>i)&1 for i in range(k))
 bits.extend([0]*(-len(bits)%8))
 p=b'\0'*4+bytes(sum(bits[j+i]<<i for i in range(8))for j in range(0,len(bits),8))
 raw=bytearray();start=0
 for x,y in [(w,h),(w//2,h//2),(w//2,h//2)]:
  plane=[]
  for i,(k,v)in enumerate(symbols[start:start+x*y]):
   left=plane[i-1] if i%x else 0;top=plane[i-x]if i>=x else 0;corner=plane[i-x-1]if i>=x and i%x else top
   pred=sorted([left,top,(left+top-corner)&255])[1] if i>=x else left
   mag=((1<<(k-1))+(v>>1))if k else 0
   plane.append((pred+(mag if v&1 else -mag))&255)
  raw.extend(plane);start+=x*y
 return p,bytes(raw)
def oracle(w,h,p):
 env=avi(w,h,p);st=json.loads(run([a.ffprobe,'-v','error','-show_streams','-of','json','pipe:'],env))['streams'][0]
 assert(st['codec_name'],st['pix_fmt'],st['width'],st['height'])==('vble','yuv420p',w,h)
 return run([a.ffmpeg,'-v','error','-xerror','-i','pipe:','-pix_fmt','yuv420p','-f','rawvideo','-'],env)
cases=[];reject=0
for w,h in [(2,2),(4,6),(8,4),(30,22),(320,240),(1920,12)]:
 for pattern in ('zero','widths','noise','fold'):
  n=w*h*3//2;r=random.Random(w+h)
  syms=[]
  for i in range(n):
   k=0 if pattern=='zero' else i%9 if pattern=='widths' else r.randrange(9) if pattern=='noise' else 8
   v=(i*17+3)%(1<<k) if pattern!='noise' else r.randrange(1<<k)
   syms.append((k,v))
  packet,raw=fixture(w,h,syms);assert oracle(w,h,packet)==raw,(w,h,pattern)
  d=[a.candidate,'video-decode','vble','yuv420p',str(w),str(h)];e=[a.candidate,'video-encode','vble','yuv420p',str(w),str(h)]
  assert run(d,packet)==raw
  native=run(e,raw);assert oracle(w,h,native)==raw==run(d,native)
  for bad in [packet[:-1],packet+b'\0',b'\1'+packet[1:],b'\0'*4+b'\0\0']:
   run(d,bad,False);reject+=1
  run(e,raw[:-1],False);reject+=1
  cases.append(dict(width=w,height=h,pattern=pattern,packet_sha=sha(packet),raw_sha=sha(raw),native_sha=sha(native)))
for w,h,pix in [(3,4,'yuv420p'),(4,3,'yuv420p'),(4,4,'yuv444p'),(0,4,'yuv420p'),(4097,4,'yuv420p')]:
 run([a.candidate,'video-decode','vble',pix,str(w),str(h)],b'',False);reject+=1
print(json.dumps(dict(profile='VBLE YUV420 intra native D and native-only E',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
