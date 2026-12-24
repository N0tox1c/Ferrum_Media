"""Abbreviated AVI1 MJPEG to self-contained JPEG vs FFmpeg 9.1 BSF."""
import argparse, hashlib, json, struct, subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):
 p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:
 assert sha(Path(v).read_bytes())==h
def run(argv,b=b''):return subprocess.check_output(argv,input=b)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
cases=[];reject=[]
import struct
from pathlib import Path
def crc(x):
 n=0xffffffff
 for b in x:
  n^=b<<24
  for _ in range(8): n=((n<<1)^ (0x04c11db7 if n&0x80000000 else 0))&0xffffffff
 return n.to_bytes(4,'big')
def section(b): return b+crc(b)
pat=section(bytes.fromhex('00b00d0001c100000001e100'))
# PMT with stream_type private data DVB descriptor
pmt=section(bytes.fromhex('02b01c0001c10000e101f00006e101f00a5908656e671000010001'))
def ts(pid,data,cc,start=True):
 assert len(data)<=184
 h=bytes([0x47,(0x40 if start else 0)|pid>>8,pid&255,(0x30 if len(data)<184 else 0x10)|cc%16])
 if len(data)<184:
  n=183-len(data); h+=bytes([n])+ (bytes([0])+bytes([0xff])*(n-1) if n else b'')
 return h+data
def pts(t):
 return bytes([(2<<4)|((t>>29)&14)|1,(t>>22)&255,((t>>14)&254)|1,(t>>7)&255,((t<<1)&254)|1])
def pes(b,t):
 h=bytes([0x80,0x80,5])+pts(t);return b'\x00\x00\x01\xbd'+struct.pack('>H',len(h)+len(b))+h+b
def seg(t,b):return bytes([0x0f,t,0,1])+struct.pack('>H',len(b))+b
def frame(i):
 if i%3==0:
  page=seg(0x10,bytes([1,(i<<4)|3]))
  extra=b''
 elif i%3==1:
  page=seg(0x10,bytes([1,(i<<4)|3,1,0,0,10,0,20]))
  extra=seg(0x11,bytes([1,0x08,0,2,0,2,0x6c,0,0,0]))
 else:
  page=seg(0x10,bytes([1,(i<<4)|3,1,0,0,10,0,20]))
  extra=seg(0x11,bytes([1,0x08,0,2,0,2,0x6c,0,0,0]))+seg(0x12,bytes([0,0]))
 return page+extra+seg(0x80,b'')
for count in (3,5,9):
 frames=[frame(i) for i in range(1,count+1)]
 out=bytearray()
 for i,f in enumerate(frames,1):
  out.extend(ts(0,b'\0'+pat,i));out.extend(ts(0x100,b'\0'+pmt,i))
  out.extend(ts(0x101,pes(b'\x20\x00'+f+b'\xff',i*90000),i))
 def probe(extra):
  return json.loads(run([a.ffprobe,'-v','error']+extra+['-f','mpegts','-show_packets','-show_data_hash','sha256','-of','json','-'],bytes(out)))['packets']
 unparsed=probe(['-fflags','+noparse+nofillin'])
 assert [int(q['size']) for q in unparsed]==[len(f)+3 for f in frames]
 assert [q['data_hash'].split(':')[1] for q in unparsed]==[sha(b'\x20\x00'+f+b'\xff') for f in frames]
 parsed=probe([])
 assert [int(q['size']) for q in parsed]==[len(f) for f in frames]
 assert [q['data_hash'].split(':')[1] for q in parsed]==[sha(f) for f in frames]
 assert [int(q['pts']) for q in parsed]==[i*90000 for i in range(1,len(frames)+1)]
 want=b''.join(struct.pack('<I',len(f))+f for f in frames)
 raw=b''.join(b'\x20\x00'+f+b'\xff' for f in frames)
 for chunk in [1,2,7,32,4096,65536]:
  assert run([a.candidate,'dvbsub-parse42',str(chunk)],raw)==want
  cases.append([count,chunk,sha(want)])
f=b'\x20\x00'+frame(3)+b'\xff'
for name,raw in [('empty',b''),('truncated',f[:-1]),('bad-prefix',bytes([0x21])+f[1:]),('bad-stream',f[:1]+b'\x01'+f[2:]),('bad-sync',f[:2]+b'\x00'+f[3:]),('bad-length',f[:6]+b'\xff\xff'+f[8:]),('no-page',b'\x20\x00'+seg(0x11,b'x')+seg(0x80,b'')+b'\xff'),('no-end',f[:-7]+b'\xff'),('bad-page',f[:-4]+b'\x02'+f[-3:]),('trailing',f+b'\x00')]:
 r=subprocess.run([a.candidate,'dvbsub-parse42','7'],input=raw,capture_output=True);assert r.returncode and not r.stdout,name
 reject.append(name)
print(json.dumps(dict(profile='DVB subtitle one complete display set per 0x20/0x00 data field; strips transport prefix/terminator, segment lengths only; no rendering, timing recovery, or MPEG TS demux',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
