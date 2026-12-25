"""Whole-key video trim on packet/tick and exact msec ranges vs FFmpeg 9.1."""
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
def command(m,start,end,num,den):return [a.candidate,'trim56',m,str(start),str(end),str(num),str(den)]
cases=[];reject=[]
with tempfile.TemporaryDirectory() as tempdir:
 for codec,rate in [('mpeg4','25'),('mpeg4','30000/1001'),('mjpeg','25')]:
  path=Path(tempdir)/'in.mp4'
  run([a.ffmpeg,'-v','error','-f','lavfi','-i','testsrc2=size=64x64:rate='+rate,'-frames:v','12','-c:v',codec,'-g','1','-f','mp4',str(path),'-y'])
  meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_data','-show_data_hash','SHA256','-of','json',str(path)]))
  num,den=map(int,meta['streams'][0]['time_base'].split('/'));rows=[]
  for q in meta['packets']:
   raw=dump(q['data']);assert sha(raw)==q['data_hash'].split(':')[1];rows.append((int(q['pts']),int(q['dts']),int(q['duration']),int('K' in q['flags']),raw))
  assert len(rows)==12 and all(x[0]==x[1] and x[3] for x in rows)
  wire=b''.join(record(*r) for r in rows);s=rows[1][0];e=rows[8][0]
  opts=[('pkt_index',0,12),('pkt_index',2,5),('pkt_index',11,12),('pkt_index',13,14),('pkt_index',4,13),('pts',s,e),('pts',s+1,e+1),('dts',s,e),('dts',s-1,e-1),('pts',-500,rows[0][0]+1)]
  # Millisecond conversion exact under this clock only; include both options
  # with 125msec multiples if needed for a rational tick intersection.
  for unit in (1,5,10,25,40,50,100,125,250,1000):
   if unit*den%(1000*num)==0:
    opts += [('msec_pt',unit,3*unit),('msec_dt',0,2*unit)];break
  for mode,start,end in opts:
   f=run([a.ffmpeg,'-v','error','-copyts','-i',str(path),'-map','0:v','-c','copy','-bsf:v',f'trim=start={start}:start_type={mode}:end={end}:end_type={mode}:trim_packets=0:preroll=0','-f','framecrc','pipe:1']).decode()
   assert f'#tb 0: {num}/{den}' in f
   oracle=[x.split(',') for x in f.splitlines() if not x.startswith('#')]
   actual=run(command(mode,start,end,num,den),wire);output=list(parse(actual));assert len(output)==len(oracle),(codec,rate,mode,start,end,len(output),len(oracle),f)
   expected=[r for r in rows if start*den<=r[0]*1000*num<end*den] if mode.startswith('msec') else [r for i,r in enumerate(rows) if start<=(i if mode=='pkt_index' else r[0])<end]
   assert output==expected
   for (pts,dts,dur,key,payload),o in zip(output,oracle):
    assert [int(f.strip()) for f in o[:5]]==[0,dts,pts,dur,len(payload)] and int(o[5].strip(),16)==zlib.adler32(payload,0)
    flags=[v.strip() for v in o[6:] if v.strip().startswith('F=')];assert key==int(not flags or int(flags[0][2:],16)&1!=0)
   cases.append([codec,rate,mode,start,end,len(output),sha(actual)])
  for label,m,l,h,n,d,x in [('empty','pkt_index',1,5,num,den,b''),('truncated','pkt_index',1,5,num,den,wire[:-1]),('bad-key','pkt_index',1,5,num,den,wire[:28]+b'\x02'+wire[29:]),('non-key','pkt_index',1,5,num,den,wire[:28]+b'\0'+wire[29:]),('zero-size','pkt_index',1,5,num,den,record(0,0,1,1,b'')),('unknown','pkt_index',1,5,num,den,record(-2**63,0,1,1,b'x')),('zero-duration','pkt_index',1,5,num,den,record(0,0,0,1,b'x')),('negative-duration','pkt_index',1,5,num,den,record(0,0,-1,1,b'x')),('reorder','pkt_index',1,5,num,den,record(1,0,1,1,b'x')),('overflow','pkt_index',1,5,num,den,record(2**63-1,2**63-1,1,1,b'x')),('overlap','pkt_index',1,5,num,den,record(0,0,2,1,b'x')+record(1,1,1,1,b'x')),('negative-index','pkt_index',-1,5,num,den,wire),('reversed','pts',5,1,num,den,wire),('equal','pts',1,1,num,den,wire),('nonintegral-msec','msec_pt',1,5,1,25,wire),('bad-tb','pts',1,5,num,0,wire)]:
   r=subprocess.run(command(m,l,h,n,d),input=x,capture_output=True,timeout=15);assert r.returncode and not r.stdout,label;reject.append([codec,rate,label])
print(json.dumps(dict(profile='trim whole-key monotonic non-reordered video packets, absolute half-open index/ticks or exact msec range, trim_packets=0/preroll=0; zero-copy and no container trim claim',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
