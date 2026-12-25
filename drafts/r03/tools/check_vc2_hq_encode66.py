"""VC-2 HQ native encoder qindex0 reversible Haar0 crossread by FFmpeg9.1; exact source and bit depths."""
import argparse,hashlib,json,random,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for v in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+v,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
def run(cmd,b=None,ok=True):
 r=subprocess.run(cmd,input=b,capture_output=True,timeout=60)
 assert ((r.returncode==0) if ok else (r.returncode!=0 and not r.stdout)),(cmd,r.returncode,r.stderr[:450])
 return r.stdout
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
for v,t in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((t+' version 9.1 ').encode())
cases=[];reject=0
for w,h,pix in [(16,16,'yuv420p'),(18,22,'yuv420p10le'),(64,48,'yuv420p'),(128,96,'yuv422p'),(96,64,'yuv444p'),(128,96,'yuv422p10le'),(128,96,'yuv420p10le'),(1280,720,'yuv420p')]:
 for pat in ('bars','noise','ends'):
  depth=10 if pix.endswith('10le') else 8;sub=4 if '420' in pix else 2 if '422' in pix else 1;n=w*h*(sub+2)//sub;limit=1<<depth;r=random.Random(w+h)
  vals=[((i*73+17)%limit if pat=='bars' else r.randrange(limit) if pat=='noise' else [0,1,limit-2,limit-1][i%4]) for i in range(n)]
  raw=bytes(vals) if depth==8 else struct.pack('<'+'H'*n,*vals)
  cmd=[a.candidate,'video-encode','dirac',pix,str(w),str(h)]
  wire=run(cmd,raw)
  units=[];at=0
  while at<len(wire):
   assert wire[at:at+4]==b'BBCD';n0=int.from_bytes(wire[at+5:at+9],'big');assert n0>=13;units.append(wire[at:at+n0]);at+=n0
  assert [u[4] for u in units]==[0,32,232,16] and at==len(wire)
  assert run([a.candidate,'dirac-parse64','64'],wire)==struct.pack('<I',sum(map(len,units[:3])))+b''.join(units[:3])+struct.pack('<I',13)+units[-1]
  meta=json.loads(run([a.ffprobe,'-v','error','-f','dirac','-show_streams','-of','json','pipe:0'],wire))['streams'][0]
  assert (meta['codec_name'],meta['width'],meta['height'],meta['pix_fmt'])==('dirac',w,h,pix)
  oracle=run([a.ffmpeg,'-v','error','-xerror','-f','dirac','-i','pipe:','-pix_fmt',pix,'-f','rawvideo','pipe:'],wire)
  assert oracle==raw,(w,h,pix,pat,sum(x!=y for x,y in zip(oracle,raw)))
  assert run([a.candidate,'video-decode','dirac',pix,str(w),str(h)],wire)==raw
  for bad in [raw[:-1],raw+b'\0']:
   run(cmd,bad,False);reject+=1
  if depth==10:
   run(cmd,b'\0\x04'+raw[2:],False);reject+=1
  cases.append(dict(width=w,height=h,pixel=pix,pattern=pat,coded_bytes=len(wire),raw_bytes=len(raw),packet_sha=sha(wire),raw_sha=sha(raw)))
for w,h,pix in [(8,8,'yuv420p'),(1282,720,'yuv420p'),(16,17,'yuv420p'),(16,16,'rgb24')]:
 run([a.candidate,'video-encode','dirac',pix,str(w),str(h)],b'',False);reject+=1
print(json.dumps(dict(profile='VC-2 HQ v2 25fps reversible Haar0 depth2 qindex0 8/10bit video range independent frame E',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
