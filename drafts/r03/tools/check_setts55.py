"""Affine, exact integral video packet timestamp correction vs setts FFmpeg 9.1."""
import argparse,hashlib,json,subprocess,struct,tempfile,zlib
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,data=b''):return subprocess.check_output(cmd,input=data,stderr=subprocess.PIPE,timeout=60)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
def dump(s):return bytes.fromhex(''.join(line.split(': ',1)[1].split('  ',1)[0].replace(' ','') for line in s.strip().splitlines()))
def record(pts,dts,duration,key,b):return struct.pack('<qqqIB',pts,dts,duration,len(b),key)+b
def parse(b):
 while b:
  assert len(b)>=29
  pts,dts,dur,n,key=struct.unpack('<qqqIB',b[:29]);assert len(b)>=29+n
  yield pts,dts,dur,key,b[29:29+n]
  b=b[29+n:]
def command(k,b,num,den):return [a.candidate,'setts55',str(k),str(b),str(num),str(den)]
cases=[];reject=[]
with tempfile.TemporaryDirectory() as tempdir:
 for codec,bf,rate in [('mpeg4',2,'25'),('mpeg4',0,'30000/1001'),('mpeg2video',2,'24')]:
  path=Path(tempdir)/'in.mp4'
  run([a.ffmpeg,'-v','error','-f','lavfi','-i','testsrc2=size=64x64:rate='+rate,'-frames:v','12','-c:v',codec,'-bf',str(bf),'-g','7','-f','mp4',str(path),'-y'])
  meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_data','-show_data_hash','SHA256','-of','json',str(path)]))
  num,den=map(int,meta['streams'][0]['time_base'].split('/'));rows=[]
  for q in meta['packets']:
   raw=dump(q['data']);assert sha(raw)==q['data_hash'].split(':')[1];rows.append((int(q['pts']),int(q['dts']),int(q['duration']),int('K' in q['flags']),raw))
  assert len(rows)==12 and (not bf or any(x[0]!=x[1] for x in rows))
  wire=b''.join(record(*r) for r in rows)
  for k,b in [(1,0),(1,den*2),(2,1024),(3,-333),(16,12345)]:
   frame=run([a.ffmpeg,'-v','error','-copyts','-i',str(path),'-map','0:v','-c','copy','-bsf:v',f'setts=pts=PTS*{k}+({b}):dts=DTS*{k}+({b}):duration=DURATION*{k}','-f','framecrc','pipe:1']).decode()
   assert f'#tb 0: {num}/{den}' in frame
   oracle=[x.split(',') for x in frame.splitlines() if not x.startswith('#')]
   actual=run(command(k,b,num,den),wire);output=list(parse(actual));assert len(output)==len(oracle)==12
   for (pts,dts,dur,key,payload),r,o in zip(output,rows,oracle):
    assert [int(f.strip()) for f in o[:5]]==[0,dts,pts,dur,len(payload)] and int(o[5].strip(),16)==zlib.adler32(payload,0)
    assert (pts,dts,dur,key,payload)==(r[0]*k+b,r[1]*k+b,r[2]*k,r[3],r[4])
    flags=[v.strip() for v in o[6:] if v.strip().startswith('F=')]
    assert key==int(not flags or int(flags[0][2:],16)&1!=0)
   cases.append([codec,bf,rate,k,b,len(output),sha(actual)])
  for label,k,b,n,d,x in [('empty',1,0,num,den,b''),('truncated',1,0,num,den,wire[:-1]),('bad-key',1,0,num,den,wire[:28]+b'\x02'+wire[29:]),('zero-size',1,0,num,den,record(0,0,0,1,b'')),('unknown-pts',1,0,num,den,record(-2**63,0,1,1,b'x')),('unknown-dts',1,0,num,den,record(0,-2**63,1,1,b'x')),('unknown-duration',1,0,num,den,record(0,0,-2**63,1,b'x')),('negative-duration',1,0,num,den,record(0,0,-1,1,b'x')),('bound-pts',1,0,num,den,record(2**47+1,0,1,1,b'x')),('bound-dts',1,0,num,den,record(0,-2**47-1,1,1,b'x')),('bound-duration',1,0,num,den,record(0,0,2**47+1,1,b'x')),('scale-zero',0,0,num,den,wire),('scale-negative',-1,0,num,den,wire),('scale-high',17,0,num,den,wire),('offset-low',1,-2**31-1,num,den,wire),('offset-high',1,2**31,num,den,wire),('bad-tb',1,0,num,0,wire)]:
   r=subprocess.run(command(k,b,n,d),input=x,capture_output=True,timeout=15);assert r.returncode and not r.stdout,label;reject.append([codec,rate,label])
print(json.dumps(dict(profile='setts linear integer video timing, fixed rational timebase, scale 1..16 and signed 32-bit offset, known signed PTS/DTS and nonnegative duration within 2^47; no expression evaluator or side data',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
