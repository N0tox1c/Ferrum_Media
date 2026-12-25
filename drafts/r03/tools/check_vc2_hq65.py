"""VC-2 HQ foreign native-coded FFmpeg9.1 intra exact raster, bounded symmetric default-matrix v2."""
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
for w,h,pix in [(64,48,'yuv420p'),(128,96,'yuv422p'),(96,64,'yuv444p'),(128,96,'yuv422p10le'),(128,96,'yuv420p10le')]:
 for wave in ('9_7','5_3','haar_noshift','haar'):
  for dep,rate in [(1,'1200k'),(4,'500k')]:
   wire=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate=25','-frames:v','1','-pix_fmt',pix,'-c:v','vc2','-strict','-2','-b:v',rate,'-wavelet_type',wave,'-wavelet_depth',str(dep),'-f','dirac','pipe:1'])
   meta=json.loads(run([a.ffprobe,'-v','error','-f','dirac','-show_streams','-of','json','pipe:0'],wire))['streams'][0]
   assert (meta['codec_name'],meta['width'],meta['height'],meta['pix_fmt'])==('dirac',w,h,pix)
   raw=run([a.ffmpeg,'-v','error','-xerror','-f','dirac','-i','pipe:','-pix_fmt',pix,'-f','rawvideo','pipe:'],wire)
   cmd=[a.candidate,'video-decode','dirac',pix,str(w),str(h)]
   assert run(cmd,wire)==raw,(w,h,pix,wave,dep)
   at=0
   while wire[at+4]!=232:at+=int.from_bytes(wire[at+5:at+9],'big')
   n=int.from_bytes(wire[at+5:at+9],'big')
   for invalid in [wire[:-1],wire+b'\0',b'X'+wire[1:],wire[:at+4]+b'\x08'+wire[at+5:],wire[:at+17]+b'\0'*8+wire[at+25:],wire[:at+5]+struct.pack('>I',n+1)+wire[at+9:]]:
    run(cmd,invalid,False);reject+=1
   cases.append(dict(width=w,height=h,pixel=pix,wavelet=wave,depth=dep,bitrate=rate,packet_sha=sha(wire),raw_sha=sha(raw)))
run([a.candidate,'video-encode','dirac','yuv420p','64','48'],bytes(4608),False);reject+=1
print(json.dumps(dict(profile='VC-2 HQ symmetric intra version 2 default matrix wavelets 0,1,3,4',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
