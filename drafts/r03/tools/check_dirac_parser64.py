"""VC-2 HQ independent sequences vs pinned FFmpeg/ffprobe 9.1."""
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
for w,h,pix in ((64,48,'yuv420p'),(128,96,'yuv422p'),(96,64,'yuv444p'),(128,96,'yuv422p10le'),(128,96,'yuv420p10le')):
 for rate,bitrate in (('25','500k'),('30000/1001','1200k')):
  wire=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate={rate}','-frames:v','3','-pix_fmt',pix,'-c:v','vc2','-strict','-2','-b:v',bitrate,'-f','dirac','pipe:1'])
  units=[];pos=0
  while pos<len(wire):
   n=int.from_bytes(wire[pos+5:pos+9],'big');assert n>=13 and wire[pos:pos+4]==b'BBCD';units.append(wire[pos:pos+n]);pos+=n
  assert pos==len(wire) and len(units)==12 and [x[4] for x in units]==[0,32,232,16]*3
  frames=[b''.join(units[i:i+3]) for i in range(0,len(units),4)]+[units[-1]]
  meta=json.loads(run([a.ffprobe,'-v','error','-f','dirac','-show_packets','-show_entries','packet=size,flags,data_hash','-show_data_hash','SHA256','-of','json','pipe:0'],wire))
  assert [(int(q['size']),q['flags'],q['data_hash']) for q in meta['packets']]==[(len(f),'K__','SHA256:'+sha(f)) for f in frames]
  expected=b''.join(struct.pack('<I',len(f))+f for f in frames)
  for n in (1,7,13,128,4096,65536):
   got=run([a.candidate,'dirac-parse64',str(n)],wire);assert got==expected
   cases.append([w,h,pix,rate,bitrate,n,len(frames),sha(got)])
  saved.append(units)
u=saved[0];b=b''.join(u[:4]);s,a0,v,e=u[:4]
for label,wire in [('empty',b''),('truncated',b[:-1]),('tail',b+b'x'),('junk-between',b+b'x'+b),('prefix',b'x'+b[1:]),('missing-aux',s+v+e),('missing-eos',s+a0+v),('missing-sequence',a0+v+e),('wrong-code',s+a0+v[:4]+b'\x08'+v[5:]+e),('bad-prev',s+a0[:9]+b'\0'*4+a0[13:]+v+e),('bad-next',s[:5]+struct.pack('>I',12)+s[9:]+a0+v+e),('bad-number',s+a0+v[:13]+struct.pack('>I',1)+v[17:]+e),('oversize',s[:5]+struct.pack('>I',9<<20)+s[9:]+a0+v+e),('bad-eos-size',s+a0+v+e[:5]+struct.pack('>I',14)+e[9:]+b'x'),('duplicate-sequence-number',b+b),('changed-sequence',b+saved[-1][4]+u[5]+u[6]+u[7])]:
 for n in (1,7,65536):
  r=subprocess.run([a.candidate,'dirac-parse64',str(n)],input=wire,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append([label,n])
print(json.dumps(dict(profile='VC-2 HQ independent sequence+aux+picture+EOS; fixed headers, exact parse links; matches FFmpeg intermediate EOS omission/terminal EOS; no sequence entropy/inter/timing',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
