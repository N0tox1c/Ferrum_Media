"""CamStudio CSCD LZO1X keyframe oracle: independently authored token streams and DWORD-padded 24-bit rows."""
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
 tag=b'CSCD';avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(p),w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',tag,0,0,0,0,1,25,0,1,len(p),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,24,tag,len(p),0,0,0,0)
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',p)))
def ext(x):assert x>0;return b'\0'*((x-1)//255)+bytes([(x-1)%255+1])
def literal(b):
 n=len(b);assert n>=4
 return (bytes([17+n]) if n<=238 else b'\0'+ext(n-18))+b
def repeat(out,dist,n):return (out[-dist:]*((n+dist-1)//dist))[:n]
def m3(out,dist,n,trail=b''):
 assert 3<=n and 1<=dist<=16384 and len(trail)<=3
 op=(bytes([32+n-2]) if n<=33 else b'\x20'+ext(n-33))+struct.pack('<H',((dist-1)<<2)|len(trail))+trail
 return op,repeat(out,dist,n)+trail
def m2(out,dist,n,trail=b''):
 assert 3<=n<=8 and 1<=dist<=2048 and len(trail)<=3
 op=bytes([((n-1)<<5)|(((dist-1)&7)<<2)|len(trail),(dist-1)>>3])+trail
 return op,repeat(out,dist,n)+trail
def m4(out,dist,n,trail=b''):
 assert dist>16384 and dist<=49151 and n>=3
 d=dist-16384;high=(d>>14)<<3;lo=d&16383
 op=(bytes([16|high|(n-2)]) if n<=9 else bytes([16|high])+ext(n-9))+struct.pack('<H',(lo<<2)|len(trail))+trail
 return op,repeat(out,dist,n)+trail
cases=[];reject=0
for w,h in [(1,1),(5,3),(16,16),(31,19),(160,120),(1920,1080)]:
 n=((3*w+3)//4)*4*h;r=random.Random(w+h);noise=r.randbytes(n)
 patterns=[('literal',literal(noise),noise)]
 if n>=12:
  seed=noise[:4];op,suffix=m3(seed,4,n-4);patterns.append(('overlap-m3',literal(seed)+op,seed+suffix))
 if n>=32:
  seed=noise[:4];out=seed;code=literal(seed)
  op,more=m2(out,4,6,b'XYZ');code+=op;out+=more
  # state 3, 0x00 -> short two-byte match at distance 1
  code+=b'\0\0';out+=out[-1:]*2
  op,more=m3(out,7,n-len(out));code+=op;out+=more;patterns.append(('m2-short-state-m3',code,out))
 if n>2055:
  seed=noise[:2050];code=literal(seed)+b'\0\0';out=seed+repeat(seed,2049,3)
  op,more=m3(out,17,n-len(out));patterns.append(('first-post-literal-far',code+op,out+more))
 if n>20000:
  seed=noise[:18000];op,more=m4(seed,17000,n-len(seed));patterns.append(('m4-far',literal(seed)+op,seed+more))
 for pat,code,plain in patterns:
  assert len(plain)==n
  coded=b'\1\0'+code+b'\x11\0\0';env=avi(w,h,coded)
  st=json.loads(run([a.ffprobe,'-v','error','-show_streams','-of','json','pipe:'],env))['streams'][0]
  assert (st['codec_name'],st['pix_fmt'],st['width'],st['height'])==('cscd','bgr24',w,h)
  stride=n//h;raw=b''.join(plain[y*stride:y*stride+w*3] for y in range(h-1,-1,-1))
  assert run([a.ffmpeg,'-v','error','-xerror','-i','pipe:','-pix_fmt','bgr24','-f','rawvideo','-'],env)==raw,(pat,w,h)
  cmd=[a.candidate,'video-decode','cscd','bgr24',str(w),str(h)]
  assert run(cmd,coded)==raw,(pat,w,h)
  for b in (coded[:-1],coded+b'\0',b'\0\0'+coded[2:],b'\3\0'+coded[2:],b'\1\0\x40\0\x11\0\0'):
   run(cmd,b,False);reject+=1
  cases.append(dict(width=w,height=h,pattern=pat,packet_sha=sha(coded),raw_sha=sha(raw)))
for w,h,pix in [(0,1,'bgr24'),(4097,1,'bgr24'),(5,3,'rgb24')]:
 run([a.candidate,'video-decode','cscd',pix,str(w),str(h)],b'',False);reject+=1
run([a.candidate,'video-encode','cscd','bgr24','4','4'],bytes(48),False);reject+=1
print(json.dumps(dict(profile='CSCD LZO1X BGR24 intra',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
