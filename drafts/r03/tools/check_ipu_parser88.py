"""Sony IPU elementary terminal-marker framing, authored opaque pictures
in ipum wrappers; exact packet extent/hash/key via pinned FFprobe."""
import argparse,hashlib,json,random,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):
 q=subprocess.run(cmd,input=b,capture_output=True,timeout=60)
 assert q.returncode==0,(cmd,q.stderr[-3000:])
 return q.stdout
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
cases=[];reject=[];end=b'\0\0\1\xb0'
def compare(w,h,pattern,frames):
 wire=b''.join(frames);wrapped=b'ipum'+struct.pack('<IHHI',len(wire),w,h,len(frames))+wire;expected=b''
 for frame in frames:expected+=struct.pack('<I',len(frame))+frame
 for ref_chunk in (3,7,1024,65536):
  j=json.loads(run([a.ffprobe,'-v','error','-f','ipu','-raw_packet_size',str(ref_chunk),'-show_packets','-show_streams','-show_entries','packet=size,flags,pos,data_hash:stream=codec_name,width,height','-show_data_hash','SHA256','-of','json','pipe:0'],wrapped))
  s=j['streams'][0];assert (s['codec_name'],s['width'],s['height'])==('ipu',w,h) and len(j['packets'])==len(frames),(pattern,ref_chunk,j)
  at=16
  for ref,v in zip(j['packets'],frames):
   assert (int(ref['size']),int(ref['pos']),ref['flags'],ref['data_hash'])==(len(v),at,'K__','SHA256:'+sha(v)),(pattern,ref_chunk,ref)
   at+=len(v)
 for chunk in (1,2,3,4,7,128,4096,65536):
  got=run([a.candidate,'ipu-parse88',str(chunk)],wire);assert got==expected,(pattern,chunk)
  cases.append([w,h,pattern,len(frames),chunk,sha(got)])
for w,h in ((16,16),(64,48),(320,240),(720,480)):
 for n,count in ((1,1),(17,3),(1023,4),(4097,5),(65537,2)):
  for pattern in ('repeat','opaque'):
   r=random.Random(13790+w+h+n)
   frames=[(bytes([0x55,i+1,0x80])*((n+2)//3))[:n+i] +end if pattern=='repeat' else r.randbytes(n+i).replace(b'\0',b'\x11')+end for i in range(count)]
   compare(w,h,pattern+f'-{n}-{count}',frames)
b=b'\x55\x80\x11'+end
for label,wire in [('empty',b''),('marker-only',end),('truncated-marker',b[:-1]),('late-truncated',b+b[:-2]),('trailing',b+b'x'),('double-marker',b+end),('no-marker',b'\x55'*33),('overlength',b'\x55'*(4<<20)+end)]:
 for c in (1,7,65536):
  q=subprocess.run([a.candidate,'ipu-parse88',str(c)],input=wire,capture_output=True,timeout=30);assert q.returncode and not q.stdout,(label,c);reject.append([label,c])
print(json.dumps(dict(profile='Sony IPU raw opaque picture envelope with nonempty body and terminal 000001B0 marker, strict EOF and quota. Authored ipum wrapper used only in FFprobe oracle; no geometry inference, demux or entropy claim.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
