"""FFmpeg9.1 rendered synthetic PGS color+alpha pixel oracle."""
import argparse,hashlib,json,random,struct,subprocess,zlib
from pathlib import Path
from tempfile import TemporaryDirectory
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):
 p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:
 assert sha(Path(v).read_bytes())==h
assert a.ffmpeg_sha=='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
assert a.ffprobe_sha=='4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154'
def run(args,b=b''):return subprocess.run(args,input=b,capture_output=True,check=True,timeout=60).stdout
def segment(ty,b):return struct.pack('>BH',ty,len(b))+b
def wrap(ty,b,t):return b'PG'+struct.pack('>II',t,t)+segment(ty,b)
def ds(cw,ch,vals):
 w,h=25,10;x,y=10,20;assert len(vals)==w*h
 pcs=struct.pack('>HHBHBBBB',cw,ch,0x10,1,0x80,0,0,1)+struct.pack('>HBBHH',1,0,0,x,y)
 wds=struct.pack('>BBHHHH',1,0,x,y,w,h)
 pds=bytes([0,0])+b''.join(bytes([i+1,*v]) for i,v in enumerate(vals))
 rle=b''.join(bytes(range(j,j+w))+b'\0\0' for j in range(1,len(vals)+1,w))
 ods=struct.pack('>HBB',1,0,0xc0)+(len(rle)+4).to_bytes(3,'big')+struct.pack('>HH',w,h)+rle
 clear=struct.pack('>HHBHBBBB',cw,ch,0x10,2,0,0,0,0)
 return [(0x16,pcs),(0x17,wds),(0x14,pds),(0x15,ods),(0x80,b'')],[(0x16,clear),(0x80,b'')]
def combine(segments):return b''.join(segment(ty,b) for ty,b in segments)
cases=[];reject=[]
with TemporaryDirectory() as td:
 d=Path(td)
 for i,(cw,ch) in enumerate([(64,48),(720,480),(1280,720),(1920,1080)]):
  rng=random.Random(500+i);vals=[(rng.randrange(16,236),rng.randrange(16,241),rng.randrange(16,241),j%256) for j in range(250)]
  vals[0]=(16,128,128,0);vals[1]=(235,128,128,255);vals[2]=(100,16,240,64);vals[3]=(128,240,16,127)
  data,clear=ds(cw,ch,vals);src=d/'test.sup'
  src.write_bytes(b''.join(wrap(ty,b,90000) for ty,b in data)+b''.join(wrap(ty,b,180000) for ty,b in clear))
  cmd=[a.ffmpeg,'-v','error','-copyts','-f','sup','-i',str(src),'-filter_complex','[0:s]format=rgba[v]','-map','[v]','-fps_mode','passthrough']
  raw=run(cmd+['-f','rawvideo','-']);frame_size=cw*ch*4
  assert len(raw)%frame_size==0
  frames=[raw[j:j+frame_size] for j in range(0,len(raw),frame_size)]
  crc=run(cmd+['-f','framecrc','-']).decode();assert '#tb 0: 1/1000000' in crc
  fields=[x.split(',') for x in crc.splitlines() if x and not x.startswith('#')]
  assert len(fields)==len(frames)
  for q,b in zip(fields,frames):assert int(q[4])==len(b) and int(q[5],16)==zlib.adler32(b,0)
  actual=run([a.candidate,'pgs-color-decode50','90000','90000'],combine(data))
  assert actual[0]==1
  cW,cH,x,y,w,h=struct.unpack_from('<6H',actual,1);assert (cW,cH,x,y,w,h)==(cw,ch,10,20,25,10)
  px=actual[13:];assert len(px)==w*h*4 and list(px[3::4])==[v[3] for v in vals]
  canvas=bytearray(frame_size)
  for row in range(h):canvas[((y+row)*cw+x)*4:((y+row)*cw+x+w)*4]=px[row*w*4:(row+1)*w*4]
  visible=[b for q,b in zip(fields,frames) if int(q[2])==1000000 and any(b)]
  assert len(visible)==1 and bytes(canvas)==visible[0]
  assert any(int(q[2])==1999999 and b==bytes(canvas) for q,b in zip(fields,frames))
  assert any(int(q[2])==2000000 and not any(b) for q,b in zip(fields,frames))
  assert run([a.candidate,'pgs-color-decode50','180000','90000'],combine(clear))==b'\0'
  cases.append([cw,ch,w,h,sha(px),sha(canvas)])
  if i==0:
   def mutate(j,off,v):
    changed=[*data];ty,b=changed[j];changed[j]=(ty,b[:off]+bytes([v])+b[off+1:]);return combine(changed)
   ambiguous,_=ds(960,540,vals)
   neg={'empty':b'','truncated':combine(data)[:-1],'luma-under':mutate(2,3,15),'luma-over':mutate(2,3,236),'chroma-under':mutate(2,4,15),'chroma-over':mutate(2,5,241),'ambiguous-matrix':combine(ambiguous),'fragmented-object':mutate(3,3,0x80),'missing-end':combine(data[:-1])}
   for k,v in neg.items():
    r=subprocess.run([a.candidate,'pgs-color-decode50','90000','90000'],input=v,capture_output=True);assert r.returncode and not r.stdout,k
    reject.append(k)
   r=subprocess.run([a.candidate,'pgs-decode49','90000','90000'],input=combine(data),capture_output=True);assert r.returncode and not r.stdout
   reject.append('color-input-default-gray-profile')
print(json.dumps(dict(profile='PGS named color limited-range BT601 SD / BT709 HD, exact RGBA arbitrary alpha, complete single object or clear',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
