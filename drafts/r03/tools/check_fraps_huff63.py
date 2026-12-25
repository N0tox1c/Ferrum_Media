"""Fraps v2-v5 independently constructed Huffman planes, FFmpeg9.1 exact raster."""
import collections,bisect,argparse,hashlib,json,random,struct,subprocess,tempfile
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
 tag={'fraps':b'FPS1','cyuv':b'CYUV'}[fmt]
 def ck(t,b):return t+struct.pack('<I',len(b))+b+b'\0'*(len(b)%2)
 def ls(t,b):return ck(b'LIST',t+b)
 avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(packet),w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',tag,0,0,0,0,1,25,0,1,len(packet),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,32,tag,len(packet),0,0,0,0)
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',packet)))
def plane(vals,uniform):
 counter=collections.Counter(vals);counts=([1]*256 if uniform else [counter.get(i,0) for i in range(256)])
 queue=sorted((c,i) for i,c in enumerate(counts));codes={}
 while len(queue)>1:
  a,b=queue[:2];del queue[:2];node=(a[0]+b[0],(a[1],b[1]))
  queue.insert(bisect.bisect_right([x[0] for x in queue],node[0]),node)
 def walk(n,code,bits):
  if isinstance(n,int):codes[n]=(code,bits)
  else:walk(n[0],code*2,bits+1);walk(n[1],code*2+1,bits+1)
 walk(queue[0][1],0,0)
 out=bytearray(struct.pack('<256I',*counts));acc=nb=0
 for v in vals:
  code,bits=codes[v];acc=(acc<<bits)|code;nb+=bits
  while nb>=32:
   nb-=32;out.extend(struct.pack('<I',acc>>nb));acc&=(1<<nb)-1
 if nb:out.extend(struct.pack('<I',acc<<(32-nb)))
 return bytes(out)
def pred(vals,w,base):
 out=bytearray();last=bytes([base])*w
 for i in range(0,len(vals),w):
  last=bytes((a+b)&255 for a,b in zip(last,vals[i:i+w]));out.extend(last)
 return out
cases=[];reject=0
for ver in (2,3,4,5):
 for w,h in ([(2,2),(6,2),(32,8),(320,240),(1920,8)] if ver%2==0 else [(1,1),(3,7),(32,8),(320,240),(1920,5)]):
  for pattern in ('uniform','skew','noise'):
   r=random.Random(63000+ver+w+h);dims=[(w,h)]*3 if ver%2 else [(w,h),(w//2,h//2),(w//2,h//2)]
   vals=[bytes((i*53+k*31)%256 if pattern=='uniform' else [0,0,0,0,255,1,7][r.randrange(7)] if pattern=='skew' else r.randrange(256) for i in range(x*y))for k,(x,y) in enumerate(dims)]
   ps=[plane(v,pattern=='uniform')for v in vals];header=bytes([ver,0,0,64,0,0,0,0])if pattern=='skew'else bytes([ver,0,0,0]);head=len(header)
   coded=header+b'FPSx'+struct.pack('<3I',16,16+len(ps[0]),16+len(ps[0])+len(ps[1]))+b''.join(ps)
   planes=[pred(v,x,128 if ver%2==0 and k else 0)for k,(v,(x,y))in enumerate(zip(vals,dims))]
   if ver%2:
    raw=bytes(v for y in range(h-1,-1,-1) for i in range(y*w,(y+1)*w) for v in ((planes[0][i]+planes[1][i])&255,planes[1][i],(planes[2][i]+planes[1][i])&255));pix=rpix='bgr24'
   else:raw=b''.join(planes);pix='yuv420p';rpix='yuvj420p'
   env=avi(w,h,'fraps',coded);st=json.loads(run([a.ffprobe,'-v','error','-show_streams','-of','json','pipe:'],env))['streams'][0]
   assert(st['codec_name'],st['pix_fmt'],st['width'],st['height'])==('fraps',rpix,w,h)
   if not ver%2:assert st['color_range']=='pc' and st['color_space']=='bt709'
   assert run([a.ffmpeg,'-v','error','-xerror','-i','pipe:','-frames:v','1','-pix_fmt',rpix,'-f','rawvideo','-'],env)==raw,(ver,w,h,pattern)
   cmd=[a.candidate,'fraps-huff-decode63',pix,str(w),str(h)]
   assert run(cmd,coded)==raw,(ver,w,h,pattern)
   for invalid in [coded[:-1],coded+b'\0\0\0\0',bytes([ver^1])+coded[1:],coded[:head]+b'BAD!'+coded[head+4:],coded[:head+4]+struct.pack('<I',12)+coded[head+8:],coded[:head+16]+bytes(1024)+coded[head+1040:]]:
    run(cmd,invalid,False);reject+=1
   cases.append(dict(version=ver,width=w,height=h,pattern=pattern,header_bytes=head,packet_sha=sha(coded),raw_sha=sha(raw)))
for w,h,pix in [(0,1,'bgr24'),(4097,1,'bgr24'),(3,3,'yuv420p'),(4,4,'rgb24')]:
 run([a.candidate,'fraps-huff-decode63',pix,str(w),str(h)],b'',False);reject+=1
print(json.dumps(dict(profile='Fraps versions 2/4 YUVJ420 BT709 and 3/5 BGR24 compressed intra, stable Huffman',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
