"""DTS BE16 core with short EXSS framing vs pinned FFmpeg."""
import argparse,hashlib,json,subprocess,struct,tempfile,zlib
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,data=b''):return subprocess.check_output(cmd,input=data,stderr=subprocess.PIPE,timeout=60)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
def exss(size,header=12,idx=0,long=0):
 bits=f'{0x64582025:032b}{0:08b}{idx:02b}{long:01b}{header-1:08b}{size-1:016b}'
 return int(bits.ljust(size*8,'0'),2).to_bytes(size,'big')
def frame_size(b):return (((b[5]&3)<<12)|(b[6]<<4)|(b[7]>>4))+1
cases=[];reject=[]
for hz in (32000,44100,48000):
 for ch in (1,2):
  pcm=b''.join(struct.pack('<h',((i*73+919)%6001)-3000) for i in range(512*ch*5))
  raw=run([a.ffmpeg,'-v','error','-f','s16le','-ar',str(hz),'-ac',str(ch),'-i','pipe:0','-strict','-2','-c:a','dca','-b:a','768k','-f','dts','pipe:1'],pcm)
  frames=[]
  while raw:
   assert raw[:4]==bytes.fromhex('7ffe8001');n=frame_size(raw);assert 96<=n<=len(raw);frames.append(raw[:n]);raw=raw[n:]
  assert len(frames)>=5
  for size in (0,32,64,256):
   # Synthetic EXSS extension header only (non-decodable asset body).
   packets=[b+(exss(size) if size else b'') for b in frames];wire=b''.join(packets)
   metadata=json.loads(run([a.ffprobe,'-v','error','-f','dts','-show_packets','-show_entries','packet=size,data_hash','-show_data_hash','SHA256','-of','json','pipe:0'],wire))
   assert [(int(q['size']),q['data_hash']) for q in metadata['packets']]==[(len(q),'SHA256:'+sha(q)) for q in packets]
   ref=run([a.ffmpeg,'-v','error','-f','dts','-i','pipe:0','-c','copy','-bsf:a','dca_core','-f','dts','pipe:1'],wire)
   result=b''.join(run([a.candidate,'dca-core58'],q) for q in packets)
   assert ref==result==b''.join(frames),(hz,ch,size,len(ref),len(result))
   cases.append([hz,ch,size,len(frames),sha(ref)])
  b=frames[0];ext=exss(32)
  for label,data in [('empty',b''),('truncated',b[:-1]),('bad-sync',b'x'+b[1:]),('trailing',b+b'x'),('extra-core',b+b),('orphan-exss',ext),('two-exss',b+ext+ext),('truncated-exss',b+ext[:-1]),('substream-index',b+exss(32,idx=1)),('bad-header',b+exss(32,header=33)),('long-header',b+exss(32,long=1)),('short-header',b+exss(32,header=1)),('little-endian',b''.join(b[i:i+2][::-1] for i in range(0,len(b),2)))]:
   r=subprocess.run([a.candidate,'dca-core58'],input=data,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append([hz,ch,label])
print(json.dumps(dict(profile='DTS BE16 core + optional single short EXSS zero structural framing; no EXSS asset/CRC/audio validation',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
