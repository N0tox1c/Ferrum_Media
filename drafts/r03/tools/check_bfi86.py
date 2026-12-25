"""FFmpeg9.1 oracle for native Brute Force & Ignorance (BFI) sequential video."""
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
STOP=b'\x80\0\0'
def command(mode,n):
 assert 1<=n<=65535
 return bytes([(mode<<6)|n]) if n<=63 else bytes([mode<<6])+struct.pack('<H',n)
def lit(b):
 return b''.join(command(0,len(b[i:i+65535]))+b[i:i+65535]for i in range(0,len(b),65535))
def fill(n,c,d):
 assert n%2==0
 out=[]
 for i in range(0,n//2,65535):
  k=min(n//2-i,65535);out.append(command(3,k)+bytes([c,d]))
 return b''.join(out)
def skip(n):return b''.join(command(2,min(n-i,65535))for i in range(0,n,65535))
def back(n,dist):
 assert n%4==0 and 1<=dist<=65535
 out=[]
 for i in range(0,n//4,255):
  k=min(n//4-i,255)
  out.append(bytes([0x40|k,dist])if k<=63 and dist<=255 else bytes([0x40,k])+struct.pack('<H',dist))
 return b''.join(out)
def pack(pkts,extra):return extra+b''.join(struct.pack('<I',len(x))+x for x in pkts)
def container(w,h,fps,pkts,extra):
 # Synthetic BFI header; one trivial unsigned PCM midpoint byte per
 # chunk because the upstream demux alternates audio/video packets.
 head=bytearray(832);head[:4]=b'BF&I';struct.pack_into('<II',head,8,835,len(pkts));struct.pack_into('<I',head,28,fps)
 struct.pack_into('<II',head,44,w,h);head[60:828]=extra;struct.pack_into('<I',head,828,22050)
 return head+b''.join(b'IVAS'+struct.pack('<IIIII',25+len(pkt),0,24,0,25)+b'\x80'+pkt for pkt in pkts)
def oracle(w,h,fps,pkts,extra,expected):
 with tempfile.TemporaryDirectory() as td:
  path=Path(td)/'sample.bfi';path.write_bytes(container(w,h,fps,pkts,extra))
  meta=json.loads(run([a.ffprobe,'-v','error','-select_streams','v:0','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height,pix_fmt,time_base,extradata_size,extradata_hash','-show_data_hash','SHA256','-of','json',str(path)]))
  st=meta['streams'][0]
  assert (st['codec_name'],st['width'],st['height'],st['pix_fmt'],st['time_base'],st['extradata_size'])==('bfi',w,h,'pal8',f'1/{fps}',768)
  assert st['extradata_hash']=='SHA256:'+sha(extra)
  assert [x['data_hash']for x in meta['packets']]==['SHA256:'+sha(pkt)for pkt in pkts]
  raw=run([a.ffmpeg,'-v','error','-xerror','-i',str(path),'-map','0:v:0','-pix_fmt','rgb24','-f','rawvideo','pipe:'])
  assert raw==expected,(w,h,fps,len(pkts),len(raw),len(expected))
  return raw
def sample(w,h,n,seed,pattern):
 r=random.Random(seed);N=w*h
 extra=bytes(r.randrange(64)for _ in range(768));pal=[bytes((v<<2)|(v>>4)for v in extra[i:i+3])for i in range(0,768,3)]
 img=bytearray();body=b''
 if pattern=='literal':
  img=bytearray(r.randrange(256)for _ in range(N));body=lit(img)
 elif pattern=='pair':
  c,d=r.randrange(256),r.randrange(256);k=N//2*2
  img=bytearray(bytes([c,d])*(k//2));body=fill(k,c,d) if k else b''
  if k<N:img.append(c);body+=lit(bytes([c]))
 elif pattern=='back':
  # Deliberately overlapping dictionary replication across line
  # boundaries, including long offset form on large frames.
  dist=min(1027,max(1,N//5));z=bytes(r.randrange(256)for _ in range(dist));img=bytearray(z);body=lit(z)
  k=(N-dist)//4*4
  if k:
   body+=back(k,dist)
   img.extend((z*((k+dist-1)//dist))[:k])
  if len(img)<N:
   z=bytes(r.randrange(256)for _ in range(N-len(img)));img.extend(z);body+=lit(z)
 else:
  while len(img)<N:
   k=min(N-len(img),r.choice([1,4,63,64,127,255,256,1020,2048,65535]))
   typ=r.randrange(3)
   if typ==0 and len(img)>0 and k>=4:
    k=k//4*4;dist=r.randrange(1,min(len(img),65535)+1);body+=back(k,dist);z=bytes(img[-dist:]);img.extend((z*((k+dist-1)//dist))[:k])
   elif typ==1 and k>=2:
    k=k//2*2;c,d=r.randrange(256),r.randrange(256);body+=fill(k,c,d);img.extend(bytes([c,d])*(k//2))
   else:
    z=bytes(r.randrange(256)for _ in range(k));body+=lit(z);img.extend(z)
 pkts=[struct.pack('<I',N)+body+STOP];expected=bytearray(b''.join(pal[x]for x in img))
 for i in range(1,n):
  at=0;limit=N if i%2==0 else max(1,N*3//4)
  body=b''
  if pattern=='pair' and i%3==1:limit=0
  while at<limit:
   k=min(limit-at,r.choice([1,2,4,63,64,127,255,256,1020,2048,65535]))
   typ=r.randrange(4)
   if typ==0:body+=skip(k)
   elif typ==1:
    z=bytes(r.randrange(256)for _ in range(k));body+=lit(z);img[at:at+k]=z
   elif typ==2 and k>=2:
    k=k//2*2;c,d=r.randrange(256),r.randrange(256);body+=fill(k,c,d);img[at:at+k]=bytes([c,d])*(k//2)
   elif typ==3 and at>0 and k>=4:
    k=k//4*4;dist=r.randrange(1,min(at,65535)+1);body+=back(k,dist);z=bytes(img[at-dist:at]);img[at:at+k]=(z*((k+dist-1)//dist))[:k]
   else:body+=skip(k)
   at+=k
  # Preserve suffix on explicit stop; full-raster packets always retain a
  # canonical EOP, allowing the FFmpeg literal decoder's lookahead.
  pkts.append(struct.pack('<I',N)+body+STOP)
  expected.extend(b''.join(pal[x]for x in img))
 return pkts,extra,bytes(expected)
cases=[];reject=0
for w,h in [(7,5),(17,13),(64,48),(160,128),(320,200),(640,480)]:
 for n,fps in [(2,15),(7,30)]:
  for pattern in ('literal','pair','back','mixed'):
   pkts,extra,expected=sample(w,h,n,w*h+n,pattern)
   raw=oracle(w,h,fps,pkts,extra,expected);wire=pack(pkts,extra)
   cmd=[a.candidate,'bfi-decode86',str(w),str(h),str(fps),str(n)]
   assert run(cmd,wire)==raw
   def p0(x):return pack([x]+pkts[1:],extra)
   def p1(x):return pack([pkts[0],x]+pkts[2:],extra)
   h4=struct.pack('<I',w*h)
   for invalid in [wire[:-1],wire+b'x',pack(pkts,bytes([64])+extra[1:]),p0(struct.pack('<I',w*h+1)+pkts[0][4:]),p0(h4+STOP),p0(h4+skip(w*h)+STOP),p0(h4+bytes([0x41,1])+STOP),p0(h4+lit(bytes(w*h+1))+STOP),p1(h4+bytes([0x41,0])+STOP),p1(h4+bytes([0x40,0,1,0])+STOP),p1(h4+skip(w*h+1)+STOP),p1(h4+STOP+b'x'),p1(h4+b'\x03x')]:
    run(cmd,invalid,True);reject+=1
   cases.append(dict(w=w,h=h,n=n,fps=fps,pattern=pattern,packet=sha(wire),raw=sha(raw)))
for w,h,fps,n in [(0,1,25,2),(641,480,25,2),(640,481,25,2),(7,5,0,2),(7,5,61,2),(7,5,25,0),(7,5,25,65)]:
 run([a.candidate,'bfi-decode86',str(w),str(h),str(fps),str(n)],b'',True);reject+=1
print(json.dumps(dict(profile='BFI indexed sequential RGB24 (fixed RGB6 palette), top-down literal/pair/overlapping backchain/skip and stop, short and extended lengths, 1..640×1..480 1..60fps',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
