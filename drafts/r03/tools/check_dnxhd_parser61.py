"""Fixed-CID progressive DNxHD parser vs pinned FFmpeg/ffprobe 9.1."""
import argparse,hashlib,json,subprocess,struct
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,data=b''):return subprocess.check_output(cmd,input=data,stderr=subprocess.PIPE,timeout=60)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
cases=[];reject=[];saved=[]
profiles=[
 (1920,1080,10,'185M','25',1235,917504),(1920,1080,8,'120M','25',1237,606208),
 (1920,1080,8,'185M','25',1238,917504),(1920,1080,8,'36M','25',1253,188416),
 (1280,720,10,'90M','25',1250,458752),(1280,720,8,'90M','25',1251,458752),
 (1280,720,8,'60M','25',1252,303104),(1920,1080,8,'145M','30000/1001',1237,606208),
 (1920,1080,8,'220M','30000/1001',1238,917504),(1280,720,8,'180M','50',1251,458752)
]
for w,h,depth,bitrate,rate,cid,extent in profiles:
 pix='yuv422p' if depth==8 else 'yuv422p10le'
 wire=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate={rate}','-frames:v','2','-pix_fmt',pix,'-c:v','dnxhd','-b:v',bitrate,'-threads','2','-f','dnxhd','pipe:1'])
 meta=json.loads(run([a.ffprobe,'-v','error','-f','dnxhd','-show_packets','-show_streams','-show_entries','packet=size,flags,data_hash:stream=width,height,pix_fmt','-show_data_hash','SHA256','-of','json','pipe:0'],wire))
 s=meta['streams'][0];assert (s['width'],s['height'],s['pix_fmt'])==(w,h,pix)
 frames=[wire[i:i+extent] for i in range(0,len(wire),extent)]
 assert len(frames)==2 and all(int.from_bytes(f[40:44],'big')==cid and f[-4:]==bytes.fromhex('600dc0de') for f in frames)
 assert [(int(q['size']),q['flags'],q['data_hash']) for q in meta['packets']]==[(len(f),'K__','SHA256:'+sha(f)) for f in frames]
 expected=b''.join(struct.pack('<IIHHB',len(f),cid,w,h,depth)+f for f in frames)
 for n in (1,43,44,4096,65536):
  got=run([a.candidate,'dnxhd-parse61',str(n)],wire);assert got==expected
  cases.append([w,h,depth,cid,rate,n,len(frames),sha(got)])
 saved.append(frames[0])
b=saved[0]
for label,wire in [('empty',b''),('truncated',b[:-1]),('tail',b+b'x'),('junk-between',b+b'x'+b),('prefix',b'x'+b[1:]),('hr-prefix',b[:4]+b'\3'+b[5:]),('interlaced',b[:5]+b'\2'+b[6:]),('height',b[:24]+b'\0\1'+b[26:]),('width',b[:26]+b'\0\1'+b[28:]),('depth',b[:33]+b'\x38'+b[34:]),('unknown-cid',b[:40]+b'\0'*4+b[44:]),('bad-marker',b[:-4]+b'\0'*4),('config-change',b+saved[-1])]:
 for n in (43,65536):
  r=subprocess.run([a.candidate,'dnxhd-parse61',str(n)],input=wire,capture_output=True,timeout=60);assert r.returncode and not r.stdout,label;reject.append([label,n])
print(json.dumps(dict(profile='fixed-CID progressive DNxHD 1235/1237/1238/1250/1251/1252/1253, 1080p/720p 4:2:2 8/10bit; frame header+extent+end marker; no DNxHR/interlace/entropy/CRC/timing',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
