"""FFmpeg9.1 independent Simbiosis IMAX sequential palette and history video."""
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
N=320*160
def chunk(t,b):return struct.pack('<II',len(b),t)+b
def pal_bgra(p):return b''.join(bytes([p[i+2]*4,p[i+1]*4,p[i]*4,255])for i in range(0,len(p),3))
def literal(b):return b''.join(bytes([0x40|len(b[i:i+63])])+b[i:i+63]for i in range(0,len(b),63))
def fill(n,v):
 return b''.join(bytes([0x80|m,v])for m in [63]*(n//63)+([n%63] if n%63 else []))
def skip(n):
 out=bytearray()
 while n:
  size=min(n,4095)
  if size<64:out.append(size)
  else:out.extend([0xc0|(size//64),size%64])
  n-=size
 return bytes(out)
def copy(off,n):return b'\x40'+struct.pack('<HB',off,n)
def record(pkt,pal=None):
 return bytes([int(pal is not None)])+(pal or b'')+struct.pack('<I',len(pkt))+pkt
def oracle(fps,records,expected):
 env=b'IMAX'+struct.pack('<IHH',len(records),fps,0x102)+bytes(10)
 for pkt,pal,_ in records:
  if pal is not None:env+=chunk(0xaa98,pal)
  env+=chunk(0xaa97,pkt)
 env+=chunk(0xaaff,b"")*8
 meta=json.loads(run([a.ffprobe,'-v','error','-f','simbiosis_imx','-select_streams','v:0','-show_packets','-show_streams','-show_entries','packet=data_hash,flags,side_data_list:stream=codec_name,width,height,pix_fmt,time_base','-show_data_hash','SHA256','-of','json','pipe:'],env))
 st=meta['streams'][0]
 assert (st['codec_name'],st['width'],st['height'],st['pix_fmt'],st['time_base'])==('simbiosis_imx',320,160,'pal8',f'1/{fps}')
 assert len(meta['packets'])==len(records)
 for i,(m,(pkt,pal,_))in enumerate(zip(meta['packets'],records)):
  assert m['data_hash']=='SHA256:'+sha(pkt)
  assert ('K' in m['flags'])==(i==0)
  assert any(x['side_data_type']=='Palette' for x in m.get('side_data_list',[]))==(pal is not None)
 decoded=run([a.ffmpeg,'-v','error','-xerror','-f','simbiosis_imx','-i','pipe:','-map','0:v:0','-frames:v',str(len(records)),'-pix_fmt','rgb24','-f','rawvideo','pipe:'],env)
 assert decoded==expected,(fps,len(records),len(decoded),len(expected))
 return decoded
def sample(seed,n,mode):
 r=random.Random(seed);pal=bytes(r.randrange(64) for _ in range(768));pal_full=pal
 if mode=='literal':
  img=bytearray(r.randrange(256) for _ in range(N));key=literal(img);history=bytearray(img[:32768])
 elif mode=='rle':
  img=bytearray(bytes([r.randrange(256)])*N);key=fill(N,img[0]);history=bytearray()
 else:
  img=bytearray();key=b'';history=bytearray()
  while len(img)<N:
   size=min(N-len(img),r.randrange(1,151));data=bytes(r.randrange(256) for _ in range(size))
   if len(img)%3==0:
    data=data[:1]*size;key+=fill(size,data[0])
   else:
    key+=literal(data);history.extend(data[:32768-len(history)])
   img.extend(data)
 records=[(key,pal,pal_bgra(pal))]
 expected=bytearray()
 def render():
  expected.extend(b''.join(bytes(x*4 for x in pal_full[i*3:i*3+3])for i in img))
 render()
 for i in range(1,n):
  pkt=b'';at=0
  # Include palette-only updates over wholly skipped pictures, plus mixed
  # literal, run, short/long skip and history commands at non-row boundaries.
  if mode=='palette' or i%5==4:pkt=skip(N)
  else:
   while at<N:
    mode_id=r.randrange(4);size=min(N-at,r.randrange(1,500))
    if mode_id==0:pkt+=skip(size)
    elif mode_id==1:
     v=r.randrange(256);pkt+=fill(size,v);img[at:at+size]=bytes([v])*size
    elif mode_id==2 or not history:
     data=bytes(r.randrange(256) for _ in range(size));pkt+=literal(data);img[at:at+size]=data;history.extend(data[:32768-len(history)])
    else:
     size=min(size,len(history),255);off=r.randrange(len(history)-size+1);pkt+=copy(off,size);img[at:at+size]=history[off:off+size]
    at+=size
  pal_update=None;canonical=None
  if i%2==1 or mode=='palette':
   k=r.choice([1,17,128,256]);pal_update=bytes(r.randrange(64)for _ in range(k*3));pal_full=pal_update+pal_full[k*3:];canonical=pal_bgra(pal_full)
  records.append((pkt,pal_update,canonical));render()
 return records,bytes(expected)
cases=[];reject=0
for fps in (1,15,24,30,60):
 for n in (2,7,12):
  for mode in ('literal','rle','mixed','palette'):
   records,expected=sample(fps+n,n,mode);wire=b''.join(record(pkt,canonical)for pkt,_,canonical in records)
   cmd=[a.candidate,'imx-decode82',str(fps),str(n)]
   raw=oracle(fps,records,expected);assert run(cmd,wire)==raw
   key,_,pal=records[0];rest=b''.join(record(pkt,canonical)for pkt,_,canonical in records[1:])
   for invalid in [wire[:-1],wire+b'x',record(key,None)+rest,record(key,pal[:-1]+b'\0')+rest,record(key[:-1],pal)+rest,record(skip(N),pal)+rest,record(key,pal)+record(copy(32767,2)+skip(N-2))+b''.join(record(pkt,canonical)for pkt,_,canonical in records[2:]),record(key,pal)+record(skip(N)+b'\x01')+b''.join(record(pkt,canonical)for pkt,_,canonical in records[2:])]:
    run(cmd,invalid,True);reject+=1
   cases.append(dict(fps=fps,n=n,mode=mode,packet=sha(wire),raw=sha(raw)))
for fps,n in [(0,2),(61,2),(25,0),(25,65)]:
 run([a.candidate,'imx-decode82',str(fps),str(n)],b'',True);reject+=1
print(json.dumps(dict(profile='Simbiosis IMAX sequential 320x160 indexed video expanded RGB24, 1..60 fps, literal/RLE/skip and initialized 32KiB literal history, explicit complete BGRA palette side updates',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
