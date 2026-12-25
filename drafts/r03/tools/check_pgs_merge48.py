"""FFmpeg9.1 PGS display-set merge oracle from authored synthetic SUP segments."""
import argparse,hashlib,json,struct,subprocess,zlib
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
def run(args,b=b''):return subprocess.check_output(args,input=b)
def segment(ty,b):return struct.pack('>BH',ty,len(b))+b
def wrap(ty,b,t):return b'PG'+struct.pack('>II',t,t)+segment(ty,b)
def ds(i,w,h,clear=False):
 pcs=struct.pack('>HHBHBBBB',w,h,0x10,i,0x80,0,0,int(not clear))
 if clear:return [(0x16,pcs),(0x80,b'')]
 pcs+=struct.pack('>HBBHH',1,0,0,10,20)
 wds=struct.pack('>BBHHHH',1,0,10,20,2,2)
 pds=bytes([0,0,0,16,128,128,0,1,100+i,128,128,255]);rle=bytes([1,1,0,0,1,1,0,0])
 ods=struct.pack('>HBB',1,0,0xc0)+(len(rle)+4).to_bytes(3,'big')+struct.pack('>HH',2,2)+rle
 return [(0x16,pcs),(0x17,wds),(0x14,pds),(0x15,ods),(0x80,b'')]
def records(pack):return b''.join(struct.pack('<qI',t,len(b))+b for t,b in pack)
cases=[];reject=[]
with TemporaryDirectory() as td:
 d=Path(td)
 for w,h,count,mode in [(1920,1080,3,'objects'),(1280,720,5,'mixed'),(720,480,3,'clear')]:
  allsets=[];pack=[];expected=[];sup=b''
  for i in range(1,count+1):
   t=i*90000;clear=mode=='clear' or mode=='mixed' and i%2==0
   data=ds(i,w,h,clear);allsets.append(data)
   pack.extend((t,segment(ty,b)) for ty,b in data)
   expected.append((t,b''.join(segment(ty,b) for ty,b in data)))
   sup+=b''.join(wrap(ty,b,t) for ty,b in data)
  f=d/'sample.sup';f.write_bytes(sup)
  doc=json.loads(run([a.ffprobe,'-v','error','-f','sup','-show_packets','-show_data_hash','sha256','-of','json',str(f)]))
  assert [(int(q['pts']),int(q['dts']),int(q['size']),q['data_hash'].split(':')[1]) for q in doc['packets']]==[(t,t,len(b),sha(b)) for t,b in pack]
  cmd=[a.ffmpeg,'-v','error','-copyts','-f','sup','-i',str(f),'-map','0:s','-c:s','copy','-bsf:s','pgs_frame_merge']
  crc=run(cmd+['-f','framecrc','-']).decode();assert '#tb 0: 1/90000' in crc
  fields=[x.split(',') for x in crc.splitlines() if x and not x.startswith('#')]
  assert len(fields)==len(expected)
  for q,(t,b) in zip(fields,expected):assert list(map(int,q[:5]))==[0,t,t,0,len(b)] and int(q[5],16)==zlib.adler32(b,0)
  assert run(cmd+['-f','data','-'])==b''.join(b for t,b in expected)
  actual=run([a.candidate,'pgs-frame-merge48'],records(pack));assert actual==records(expected)
  cases.append([w,h,count,mode,len(pack),sha(actual)])
  if mode=='objects':
   first=pack[:5];t=first[0][0]
   def change(i,b):return records(first[:i]+[(t,b)]+first[i+1:])
   neg={
    'empty':b'',
    'truncated-record':records(first)[:-1],
    'missing-end':records(first[:-1]),
    'missing-pcs':records(first[1:]),
    'wrong-timing':records(first[:1]+[(t+1,first[1][1])]+first[2:]),
    'wrong-order':records([first[0],first[2],first[1],first[3],first[4]]),
    'cropped':change(0,first[0][1][:17]+b'\x80'+first[0][1][18:]),
    'fragmented-object':change(3,first[3][1][:6]+b'\x80'+first[3][1][7:]),
    'wrong-object-length':change(3,first[3][1][:9]+b'\xff'+first[3][1][10:]),
    'nonempty-end':change(4,b'\x80\0\1\0'),
   }
   for k,v in neg.items():
    r=subprocess.run([a.candidate,'pgs-frame-merge48'],input=v,capture_output=True);assert r.returncode and not r.stdout,k
    reject.append(k)
print(json.dumps(dict(profile='PGS whole segment packets: one uncropped complete object display set or clear, explicit shared timing; no RLE/SUP decode',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
