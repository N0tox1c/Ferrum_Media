"""FFmpeg9.1 oracle for native QPEG intra and no-motion delta sequences."""
import argparse,hashlib,json,random,struct,subprocess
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
def avi(w,h,fps,pkts,extra):
 def ck(t,b):return t+struct.pack('<I',len(b))+b+b'\0'*(len(b)%2)
 def ls(t,b):return ck(b'LIST',t+b)
 tag=b'QPEG';n=len(pkts);mx=max(map(len,pkts));avih=struct.pack('<14I',1000000//fps,0,0,0,n,0,1,mx,w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',tag,0,0,0,0,1,fps,0,n,mx,0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,8,tag,0,0,0,256,0)+extra
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',b''.join(ck(b'00dc',x)for x in pkts)))
def pack(pkts,extra):return extra+b''.join(struct.pack('<I',len(x))+x for x in pkts)
def oracle(w,h,fps,pkts,extra,expected):
 env=avi(w,h,fps,pkts,extra)
 meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash,side_data_list:stream=codec_name,width,height,pix_fmt,time_base,extradata_size,extradata_hash','-show_data_hash','SHA256','-of','json','pipe:'],env))
 st=meta['streams'][0]
 assert (st['codec_name'],st['width'],st['height'],st['pix_fmt'],st['time_base'],st['extradata_size'])==('qpeg',w,h,'pal8',f'1/{fps}',1024)
 assert st['extradata_hash']=='SHA256:'+sha(extra)
 assert [x['data_hash']for x in meta['packets']]==['SHA256:'+sha(pkt)for pkt in pkts]
 assert any(x['side_data_type']=='Palette'for x in meta['packets'][0].get('side_data_list',[]))
 decoded=run([a.ffmpeg,'-v','error','-xerror','-i','pipe:','-pix_fmt','rgb24','-f','rawvideo','pipe:'],env)
 assert decoded==expected,(w,h,fps,len(pkts),len(decoded),len(expected))
 return decoded
def head(mode,table=bytes(128)):return bytes(4)+table+bytes([0,mode])
def ilit(b):
 n=len(b)-1
 if n<128:return bytes([n])+b
 if n<16384:return bytes([0x80|(n>>8),n&255])+b
 return bytes([0xc0|(n>>16)])+struct.pack('>H',n&65535)+b
def irun(n,v):
 out=[]
 while n:
  if n==1:out.append(bytes([0,v]));break
  k=min(n,65537);m=k-2
  if m<16:out.append(bytes([0xe0+m,v]))
  elif m<2048:out.append(bytes([0xf0|(m>>8),m&255,v]))
  else:out.append(bytes([0xf8])+struct.pack('>H',m)+bytes([v]))
  n-=k
 return b''.join(out)
def dlit(b):return b''.join(bytes([0xc0|len(b[i:i+32])-1])+b[i:i+32]for i in range(0,len(b),32))
def drun(n,v):
 out=[]
 while n:
  k=min(n,32);out.append(bytes([0xc0,v]) if k==1 else bytes([0xe0|k-1,v]));n-=k
 return b''.join(out)
def skip(n):
 out=[]
 while n:
  k=min(n,575)
  if k==1:out.append(b'\0')
  elif k<64:out.append(bytes([0x80|k]))
  elif k<320:out.append(bytes([0x80,k-64]))
  else:out.append(bytes([0x81,k-320]))
  n-=k
 return b''.join(out)
def sample(w,h,n,seed,pattern):
 r=random.Random(seed);N=w*h
 palette=[bytes(r.randrange(256)for _ in range(3))for _ in range(256)]
 extra=b''.join(bytes([p[2],p[1],p[0],0])for p in palette)
 img=bytearray();pkts=[];expected=bytearray()
 for i in range(n):
  if i==0 or (i==3 and pattern=='refresh'):
   img=bytearray();body=b''
   if pattern=='literal':
    img=bytearray(r.randrange(256)for _ in range(N));body=ilit(img)
   elif pattern=='solid':
    v=r.randrange(256);img=bytearray([v])*N;body=irun(N,v)
   else:
    while len(img)<N:
     k=min(N-len(img),r.choice([1,4,16,128,255,2049,16385,65537]))
     if r.randrange(2):
      z=bytes(r.randrange(256)for _ in range(k));body+=ilit(z);img.extend(z)
     else:
      v=r.randrange(256);body+=irun(k,v);img.extend(bytes([v])*k)
   p=head(0x10)+body+b'\xfc'
  else:
   table=bytes(r.randrange(256)for _ in range(128));body=b'';at=0;limit=N if i%2==0 else max(1,N*3//4)
   if pattern=='solid' and i%2:limit=0
   while at<limit:
    typ=r.randrange(4);k=min(limit-at,r.choice([1,2,16,32,63,64,319,320,575,1023]))
    if typ==0:body+=skip(k)
    elif typ==1:
     z=bytes(r.randrange(256)for _ in range(k));body+=dlit(z);img[at:at+k]=z
    elif typ==2:
     v=r.randrange(256);body+=drun(k,v);img[at:at+k]=bytes([v])*k
    else:
     k=min(k,32);ids=bytes(r.randrange(1,128)for _ in range(k));body+=ids;img[at:at+k]=bytes(table[j]for j in ids)
    at+=k
   p=head(0,table)+body+(b'\xe0' if at!=N or i%3 else b'')
  pkts.append(p)
  for y in range(h-1,-1,-1):expected.extend(b''.join(palette[x]for x in img[y*w:(y+1)*w]))
 return pkts,extra,bytes(expected)
cases=[];reject=0
for w,h in [(7,5),(17,13),(64,48),(160,128),(320,200),(640,480)]:
 for n,fps in [(2,15),(7,30)]:
  for pattern in ('solid','literal','mixed','refresh'):
   pkts,extra,expected=sample(w,h,n,w*h+n,pattern)
   raw=oracle(w,h,fps,pkts,extra,expected);wire=pack(pkts,extra)
   cmd=[a.candidate,'qpeg-decode84',str(w),str(h),str(fps),str(n)]
   assert run(cmd,wire)==raw
   def p0(x):return pack([x]+pkts[1:],extra)
   def p1(x):return pack([pkts[0],x]+pkts[2:],extra)
   for invalid in [wire[:-1],wire+b'x',pack(pkts,extra[:3]+b'\x01'+extra[4:]),p0(head(1)+b'\xe0'),p0(head(0)+b'\xe0'),p0(head(0x10)+b'\xfc'),p0(head(0x10)+irun(w*h+1,7)),p0(head(0x10)+b'\xc0\xff'),p1(head(0)+skip(w*h+1)+b'\xe0'),p1(head(0)+b'\xc1x'),p1(head(0)+b'\xe0x')]:
    run(cmd,invalid,True);reject+=1
   cases.append(dict(w=w,h=h,n=n,fps=fps,pattern=pattern,packet=sha(wire),raw=sha(raw)))
for w,h,fps,n in [(0,1,25,2),(641,480,25,2),(640,481,25,2),(7,5,0,2),(7,5,61,2),(7,5,25,0),(7,5,25,65)]:
 run([a.candidate,'qpeg-decode84',str(w),str(h),str(fps),str(n)],b'',True);reject+=1
print(json.dumps(dict(profile='Q-team QPEG sequential RGB24, fixed BGR0 palette, bottom-up intra RLE/literal and no-motion delta table/run/literal/skip/stop, 1..640×1..480 1..60fps',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
