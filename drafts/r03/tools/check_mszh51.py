"""Synthetic LCL MSZH AVI packet transport. No FFmpeg encoder exists.
Known-answer rasters and native/FFmpeg9.1 decoder equality, including overlap.
"""
import argparse,hashlib,json,random,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
def run(c,b=None,ok=True):
 r=subprocess.run(c,input=b,capture_output=True,timeout=60)
 if ok:assert not r.returncode,(c,r.stderr)
 else:assert r.returncode and not r.stdout,(c,r.returncode)
 return r.stdout
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
def avi(w,h,extra,sample):
 def ck(t,b):return t+struct.pack('<I',len(b))+b+b'\0'*(len(b)%2)
 def ls(t,b):return ck(b'LIST',t+b)
 avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(sample),w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',b'MSZH',0,0,0,0,1,25,0,1,len(sample),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',48,w,h,1,24,b'MSZH',w*h*3,0,0,0,0)+extra
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',sample)))
def compressed(n,kind,r):
 raw=bytearray();tokens=[]
 while len(raw)<n:
  if kind=='mixed' and len(raw)>=4 and r.randrange(4)>0:
   dist=r.choice([1,2,3,min(2047,len(raw)),r.randint(1,min(2047,len(raw)))])
   count=r.choice([1,min(32,(n-len(raw))//4),r.randint(1,min(32,(n-len(raw))//4))])
   tokens.append((1,struct.pack('<H',(count-1)<<11|dist)))
   for _ in range(count*4):raw.append(raw[-dist])
  else:
   v=bytes(r.randrange(256) for _ in range(4));raw+=v;tokens.append((0,v))
 out=bytearray()
 for i in range(0,len(tokens),8):
  group=tokens[i:i+8];out.append(sum(flag<<(7-j) for j,(flag,_) in enumerate(group)))
  for _,v in group:out+=v
 return bytes(raw),bytes(out)
def cmd(w,h,e,f='bgr24'):return [a.candidate,'mszh-decode51',f,str(w),str(h),e.hex()]
cases=[];reject=[]
for w,h in [(4,1),(4,7),(8,3),(20,13),(68,47),(320,240)]:
 for idx,kind in enumerate(['stored','literal','mixed']):
  r=random.Random(51000+w*3+h+idx)
  raw,packet=compressed(w*h*3,kind,r);extra=bytes([4,0,0,0,2,int(kind=='stored'),0,1])
  if kind=='stored':packet=raw
  expected=b''.join(raw[y*w*3:(y+1)*w*3] for y in reversed(range(h)))
  b=avi(w,h,extra,packet)
  chk=json.loads(run([a.ffprobe,'-v','error','-show_streams','-of','json','pipe:0'],b))['streams'][0]
  assert (chk['codec_name'],chk['pix_fmt'],chk['width'],chk['height'])==('mszh','bgr24',w,h)
  oracle=run([a.ffmpeg,'-nostdin','-v','error','-xerror','-i','pipe:0','-frames:v','1','-pix_fmt','bgr24','-f','rawvideo','pipe:1'],b)
  assert run(cmd(w,h,extra),packet)==oracle==expected
  cases.append(dict(w=w,h=h,kind=kind,packet=sha(packet),raw=sha(expected)))
  for reason,other in [('truncated',packet[:-1]),('trailing',packet+b'\0')]:
   run(cmd(w,h,extra),other,False);reject.append([w,h,kind,reason])
e=bytes([4,0,0,0,2,0,0,1])
# Construct one deterministic packet with all 32 copy lengths and selected
# byte distances including the unaligned overlap and 2047-byte maximum.
r=random.Random(920)
base=bytes(r.randrange(256) for _ in range(2048));expected=bytearray(base)
ops=[(0,base[i:i+4]) for i in range(0,len(base),4)]
for length in range(1,33):
 for distance in (1,2,3,4,511,1024,2047):
  ops.append((1,struct.pack('<H',((length-1)<<11)|distance)))
  for _ in range(length*4):expected.append(expected[-distance])
# Pad to an integral four-pixel BGR24 row. Use a single 4-pixel column
# to also verify bottom-up ordering across the whole packet.
while len(expected)%12:ops.append((0,b'abcd'));expected.extend(b'abcd')
packet=bytearray()
for i in range(0,len(ops),8):
 group=ops[i:i+8];packet.append(sum(z<<(7-j) for j,(z,_) in enumerate(group)))
 for _,v in group:packet.extend(v)
h=len(expected)//12;w=4
raster=b''.join(expected[i:i+12] for i in reversed(range(0,len(expected),12)))
ref=run([a.ffmpeg,'-v','error','-xerror','-i','pipe:0','-frames:v','1','-pix_fmt','bgr24','-f','rawvideo','pipe:1'],avi(w,h,e,bytes(packet)))
assert ref==raster==run(cmd(w,h,e),bytes(packet))
cases.append(dict(w=w,h=h,kind='all-32-run-lengths-7-distances',packet=sha(packet),raw=sha(raster)))
for what,b in [('start-reference',bytes.fromhex('800100')),('zero-distance',bytes.fromhex('40010203040008')),('back-before-start',bytes.fromhex('40010203040508')),('overshoot',bytes.fromhex('40010203040110')),('unused-tag',bytes.fromhex('41010203040108'))]:
 run(cmd(4,1,e),b,False);reject.append(what)
for i in range(8):
 x=bytearray(e);x[i]^=128;run(cmd(4,1,x),b'',False);reject.append('invalid private byte '+str(i))
for w,h,f in [(1,4,'bgr24'),(0,1,'bgr24'),(8192,1,'bgr24'),(4,1,'rgb24')]:
 run(cmd(w,h,e,f),b'',False);reject.append([w,h,f])
print(json.dumps(dict(profile='MSZH BGR24 single-slice stored/LZ, bottom-up, width divisible by four; decode only',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,positive=len(cases),reject_count=len(reject),cases=cases,rejected=reject),indent=2))
