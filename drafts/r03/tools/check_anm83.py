"""FFmpeg9.1 oracle for native Deluxe Paint ANM record sequences; synthetic only."""
import argparse,hashlib,json,random,struct,subprocess,tempfile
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
PREFIX=b'\x42\0\0\0';STOP=b'\x80\0\0'
def ext(op,n):return b'\x80'+struct.pack('<H',(op<<14)|n)
def lit(b):
 out=[]
 while b:
  n=min(len(b),16383);out.append((bytes([n]) if n<=127 else ext(2,n))+b[:n]);b=b[n:]
 return b''.join(out)
def fill(n,v):
 out=[]
 while n:
  k=min(n,16383);out.append(bytes([0,k,v]) if k<=255 else ext(3,k)+bytes([v]));n-=k
 return b''.join(out)
def skip(n):
 out=[]
 while n:
  k=min(n,32767)
  if k<=127:out.append(bytes([128+k]))
  elif k<=16383:out.append(ext(0,k))
  elif k==16384:out.append(ext(0,16383)+b'\x81')
  else:out.append(ext(1,k-16384))
  n-=k
 return b''.join(out)
def pack(pkts,extra):return extra+b''.join(struct.pack('<I',len(b))+b for b in pkts)
def wrap(w,h,fps,pkts,extra):
 # Standard LPF page table, one complete record per 64KiB page. No
 # continuation, loop record, color cycle or non-bitmap record.
 head=bytearray(128);head[:4]=b'LPF ';struct.pack_into('<HHIHH',head,4,256,len(pkts),len(pkts),1,1280);head[16:20]=b'ANIM'
 struct.pack_into('<HH',head,20,w,h);head[29]=head[31]=1;struct.pack_into('<IH',head,64,len(pkts),fps)
 table=bytearray(1536);pages=[]
 for i,pkt in enumerate(pkts):
  assert len(pkt)<=65526
  struct.pack_into('<HHH',table,i*6,i,1,len(pkt))
  b=struct.pack('<HHHHH',i,1,len(pkt),0,len(pkt))+pkt
  pages.append(b+bytes(65536-len(b)))
 return head+extra+table+b''.join(pages)
def oracle(w,h,fps,pkts,extra,expected):
 with tempfile.TemporaryDirectory() as td:
  path=Path(td)/'sample.anm';path.write_bytes(wrap(w,h,fps,pkts,extra))
  meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash,flags:stream=codec_name,width,height,pix_fmt,time_base,extradata_size,extradata_hash','-show_data_hash','SHA256','-of','json',str(path)]))
  st=meta['streams'][0]
  assert (st['codec_name'],st['width'],st['height'],st['pix_fmt'],st['time_base'],st['extradata_size'])==('anm',w,h,'pal8',f'1/{fps}',1152)
  assert st['extradata_hash']=='SHA256:'+sha(extra)
  assert [x['data_hash']for x in meta['packets']]==['SHA256:'+sha(pkt)for pkt in pkts]
  assert ['K'in x['flags']for x in meta['packets']]==[i==0 for i in range(len(pkts))]
  decoded=run([a.ffmpeg,'-v','error','-xerror','-i',str(path),'-pix_fmt','rgb24','-f','rawvideo','pipe:'])
  assert decoded==expected,(w,h,fps,len(pkts),len(decoded),len(expected))
  return decoded
def sample(w,h,n,seed,pattern):
 r=random.Random(seed);N=w*h
 palette=[bytes(r.randrange(256)for _ in range(3))for _ in range(256)]
 extra=bytes(128)+b''.join(bytes([p[2],p[1],p[0],0])for p in palette)
 img=bytearray();key=b''
 if pattern=='literal' and N<50000:
  img=bytearray(r.randrange(256)for _ in range(N));key=lit(img)
 elif pattern=='solid':
  v=r.randrange(256);img=bytearray([v])*N;key=fill(N,v)
 else:
  # bounded sparse literal data even at 640x480, interwoven with
  # long run commands and cross-row scan order.
  while len(img)<N:
   nseg=min(N-len(img),r.choice([1,13,127,255,256,1023,16380]))
   if len(img)%7==0 and nseg<2048:
    z=bytes(r.randrange(256)for _ in range(nseg));key+=lit(z);img.extend(z)
   else:
    v=r.randrange(256);key+=fill(nseg,v);img.extend(bytes([v])*nseg)
 packets=[PREFIX+key+STOP]
 expected=bytearray(b''.join(palette[x]for x in img))
 for i in range(1,n):
  # Explicit stop after partially updated prefix, unchanged suffix;
  # include long skip across rows and complete no-stop packets.
  if pattern=='stop' and i%2==0:
   p=PREFIX+STOP
  else:
   at=0;limit=N if i%2==0 else max(1,N*3//4)
   p=PREFIX+bytes([0,0,r.randrange(256)]) # no-op fill
   while at<limit:
    k=min(limit-at,r.choice([1,7,127,128,255,256,513,8191,16383,16384,20001]))
    typ=r.randrange(3)
    if typ==0 or k>1024 and typ==1:p+=skip(k)
    elif typ==1:
     z=bytes(r.randrange(256)for _ in range(k));p+=lit(z);img[at:at+k]=z
    else:
     v=r.randrange(256);p+=fill(k,v);img[at:at+k]=bytes([v])*k
    at+=k
   if i%2 or len(p)<7:p+=STOP
  packets.append(p)
  expected.extend(b''.join(palette[x]for x in img))
 return packets,extra,bytes(expected)
cases=[];reject=0
for w,h in [(7,5),(17,13),(64,48),(160,128),(320,200),(640,480)]:
 for n,fps in [(2,15),(7,30)]:
  for pattern in ('solid','literal','mixed','stop'):
   pkts,extra,expected=sample(w,h,n,w*h+n,pattern)
   raw=oracle(w,h,fps,pkts,extra,expected);wire=pack(pkts,extra)
   cmd=[a.candidate,'anm-decode83',str(w),str(h),str(fps),str(n)]
   assert run(cmd,wire)==raw
   def p0(x):return pack([x]+pkts[1:],extra)
   def p1(x):return pack([pkts[0],x]+pkts[2:],extra)
   for invalid in [wire[:-1],wire+b'x',pack(pkts,bytes([1])+extra[1:]),pack(pkts,extra[:131]+b'\x01'+extra[132:]),p0(b'\x41'+pkts[0][1:]),p0(PREFIX+STOP),p0(PREFIX+skip(w*h)+STOP),p0(PREFIX+lit(b'\x11')+STOP),p1(PREFIX+skip(w*h+1)+STOP),p1(PREFIX+ext(2,0)+STOP),p1(PREFIX+bytes([127])+b'x'),p1(PREFIX+STOP+b'x')]:
    run(cmd,invalid,True);reject+=1
   cases.append(dict(w=w,h=h,n=n,fps=fps,pattern=pattern,packet=sha(wire),raw=sha(raw)))
for w,h,fps,n in [(0,1,25,2),(641,480,25,2),(640,481,25,2),(7,5,0,2),(7,5,61,2),(7,5,25,0),(7,5,25,65)]:
 run([a.candidate,'anm-decode83',str(w),str(h),str(fps),str(n)],b'',True);reject+=1
print(json.dumps(dict(profile='Deluxe Paint ANM sequential RGB24 indexed expansion, fixed BGR0 palette, short/long literal/fill/skip and stop, 1..640×1..480, 1..60fps',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
