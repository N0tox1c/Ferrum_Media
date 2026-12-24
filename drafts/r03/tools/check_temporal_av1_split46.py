"""FFmpeg9.1 AV1 temporal-unit split oracle with actual libaom ALTREF frames."""
import argparse,hashlib,json,struct,subprocess
from pathlib import Path
from tempfile import TemporaryDirectory
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha','fixture-generator','fixture-generator-sha'):
 p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha),(a.fixture_generator,a.fixture_generator_sha)]:
 assert sha(Path(v).read_bytes())==h
assert a.ffmpeg_sha=='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
assert a.ffprobe_sha=='4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154'
assert a.fixture_generator_sha=='51ed6e2755d9e0a99607670e0783784be02bde417c933e7fc41ec5693b450983'
def run(args,b=b''):return subprocess.check_output(args,input=b)
def read_ivf(raw):
 assert raw[:4]==b'DKIF' and raw[8:12]==b'AV01'
 b=raw[32:];pack=[]
 while b:
  n,pts=struct.unpack_from('<IQ',b);assert n>0 and len(b)>=12+n
  pack.append((pts,b[12:12+n]));b=b[12+n:]
 return pack
def make_ivf(header,pack):
 h=bytearray(header);struct.pack_into('<I',h,24,len(pack))
 return h+b''.join(struct.pack('<IQ',len(b),t)+b for t,b in pack)
def obus(b):
 while b:
  h=b[0];assert h&0x87==2;i=1;n=0;s=0
  while True:
   v=b[i];i+=1;n|=(v&127)<<s;s+=7
   if v<128:break
  assert n+i<=len(b)
  yield (h>>3)&15,b[:i+n],b[i:i+n];b=b[i+n:]
def parts(tu):
 out=[];cur=b'';hidden=shown=0
 for ty,wire,body in obus(tu):
  cur+=wire
  if ty in (3,6):
   visible=bool(body[0]&(0x80 if ty==3 else 0x10))
   if visible:shown+=1
   else:hidden+=1
   out.append(cur);cur=b''
 assert not cur and shown==1
 return out,hidden
def records(pack):return b''.join(struct.pack('<qI',t,len(b))+b for t,b in pack)
import zlib
cases=[];reject=[]
with TemporaryDirectory() as td:
 d=Path(td)
 for i,(w,h,frames) in enumerate([(64,64,25),(96,64,32),(96,96,39)]):
  orig=d/'orig.ivf';split=d/'split.ivf'
  run([a.fixture_generator,'-v','error','-y','-f','lavfi','-i',f'testsrc2=s={w}x{h}:r=25','-frames:v',str(frames),'-c:v','libaom-av1','-cpu-used','6','-lag-in-frames','20','-auto-alt-ref','1','-g','24','-threads','2','-f','ivf',str(orig)])
  raw=orig.read_bytes();base=read_ivf(raw);assert len(base)==frames
  expected=[];hidden=0
  for t,b in base:
   pp,hh=parts(b);hidden+=hh;expected.extend((t,x) for x in pp)
  assert hidden>0 and len(expected)>len(base)
  probe=json.loads(run([a.ffprobe,'-v','error','-f','ivf','-show_packets','-show_data_hash','sha256','-of','json',str(orig)]))['packets']
  assert [(int(q['pts']),int(q['size']),q['data_hash'].split(':')[1]) for q in probe]==[(t,len(b),sha(b)) for t,b in base]
  # Framecrc is a packet-preserving oracle: unlike IVF, no implicit TD
  # insertion or DTS retiming of hidden split frames occurs. Verify timing
  # and packet sizes/checksums. IVF cross-check supplies independent bytes.
  cmd=[a.ffmpeg,'-v','error','-f','ivf','-i',str(orig),'-map','0:v','-c:v','copy','-bsf:v','av1_frame_split']
  crc=run(cmd+['-f','framecrc','-']).decode();assert '#tb 0: 1/25' in crc
  fields=[x.split(',') for x in crc.splitlines() if x and not x.startswith('#')]
  assert len(fields)==len(expected)
  for f,(t,b) in zip(fields,expected):
   assert list(map(int,f[:5]))==[0,t,t,1,len(b)] and int(f[5],16)==zlib.adler32(b,0)
  run(cmd+['-y','-f','ivf',str(split)])
  # IVF output muxer adds a TD for continuation and increments DTS;
  # normalize only this documented/observed muxer-added 2-byte prefix.
  oracle=read_ivf(split.read_bytes());assert len(oracle)==len(expected)
  for (_,wire),(_,b) in zip(oracle,expected):
   assert wire==(b if b.startswith(b'\x12\0') else b'\x12\0'+b)
  actual=run([a.candidate,'av1-frame-split46'],records(base));assert actual==records(expected)
  assert run([a.candidate,'av1-frame-merge45'],actual)==records(base)
  cases.append([w,h,frames,len(expected),hidden,sha(actual)])
  if i==0:
   first=base[0];j=next(j for j,(t,b) in enumerate(base) if len(parts(b)[0])>1)
   fragment=parts(base[j][1])[0][0]
   neg={
    'missing-initial-td':records([(first[0],first[1][2:])]),
    'hidden-only-tu':records(base[:j]+[(base[j][0],fragment)]),
    'continuation-after-shown':records([(first[0],first[1]+b'\x1a\x01\x80')]),
    'empty':b'',
    'truncated-record':records(base)[:-1],
    'extension-header':records([(first[0],bytes([first[1][0]|4])+first[1][1:])]),
    'second-td':records([(first[0],first[1]+b'\x12\0')]),
    'corrupt-length':records([(first[0],b'\x12\0\x32\x80')]),
    'missing-sequence':records([(0,b'\x12\0\x32\x01\x10')]),
   }
   for k,v in neg.items():
    r=subprocess.run([a.candidate,'av1-frame-split46'],input=v,capture_output=True);assert r.returncode and not r.stdout,k
    reject.append(k)
print(json.dumps(dict(profile='low-overhead regular sequence complete AV1 temporal units; split raw frame OBUs with original timing, one shown terminal frame, no entropy or tile assembly',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,fixture_generator=a.fixture_generator_sha,cases=cases,reject=reject)))
