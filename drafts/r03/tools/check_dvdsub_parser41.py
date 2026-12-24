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
def spu(pad):
 # Two field offsets, a synthetic control command sequence; pad occupies
 # the opaque pixel-data region. No bitmap decode asserted.
 ctrl=6+pad
 cmd=struct.pack('>HH',0,ctrl)+bytes([1,3,0x12,0x34,4,0xff,0xff,5,0,0,1,0,0,1,6,0,4,0,5,255])
 data=bytes([0x90,0x90])+bytes(pad)+cmd
 return struct.pack('>HH',len(data)+4,ctrl)+data
def pts(t):
 return bytes([(2<<4)|((t>>29)&14)|1,(t>>22)&255,((t>>14)&254)|1,(t>>7)&255,((t<<1)&254)|1])
def pes(b,t):
 h=bytes([0x80,0x80,5])+pts(t)+bytes([0x20]);return b'\0\0\1\xbd'+struct.pack('>H',len(h)+len(b))+h+b
frames=[spu(n) for n in [0,5,21,250,512]]
for split in [4,10,19,25]:
 inp=b''.join(pes(f[:split],i*90000)+pes(f[split:],i*90000) for i,f in enumerate(frames,1))+b'\0\0\1\xb9'
 def probe(extra):
  return json.loads(run([a.ffprobe,'-v','error']+extra+['-f','mpeg','-show_packets','-show_data_hash','sha256','-of','json','-'],inp))['packets']
 # With noparse, actual demuxed PES chunks are separate; normal FFprobe
 # combines them through the installed DVD subtitle parser.
 unparsed=probe(['-fflags','+noparse+nofillin'])
 assert [int(q['size']) for q in unparsed]==[n for f in frames for n in [split,len(f)-split]]
 parsed=probe([])
 assert [int(q['size']) for q in parsed]==[len(f) for f in frames]
 assert [q['data_hash'].split(':')[1] for q in parsed]==[sha(f) for f in frames]
 assert [int(q['pts']) for q in parsed]==[i*90000 for i in range(1,len(frames)+1)]
 want=b''.join(struct.pack('<I',len(f))+f for f in frames)
 for chunk in [1,2,7,32,4096,65536]:
  assert run([a.candidate,'dvdsub-parse41',str(chunk)],b''.join(frames))==want
  cases.append([split,chunk,len(frames),sha(want)])
for name,raw in [('empty',b''),('truncated',frames[0][:-1]),('zero-size',b'\0\0'+frames[0][2:]),('tiny-size',b'\0\x08'+frames[0][2:]),('control-under',frames[0][:2]+b'\0\x03'+frames[0][4:]),('control-over',frames[0][:2]+b'\xff\xff'+frames[0][4:]),('trailing',frames[0]+b'\x00')]:
 r=subprocess.run([a.candidate,'dvdsub-parse41','7'],input=raw,capture_output=True);assert r.returncode and not r.stdout,name
 reject.append(name)
print(json.dumps(dict(profile='DVD subtitle ordinary SPU aligned size/control extent parser; no RLE, timing recovery, or MPEG PS demux',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
