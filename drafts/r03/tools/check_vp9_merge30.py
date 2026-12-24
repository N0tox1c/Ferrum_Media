"""VP9 two-pass real altref superframes; external FFmpeg9.1 merge oracle."""
import argparse,hashlib,json,pathlib,subprocess,tempfile,struct
a=argparse.ArgumentParser()
for k in ('ffmpeg','ffmpeg-sha','producer','producer-sha','candidate','candidate-sha'):a.add_argument('--'+k,required=True)
a=a.parse_args();ff=a.ffmpeg;fm=a.candidate;gen=a.producer
def sha(x):return hashlib.sha256(x).hexdigest()
for k in ('ffmpeg','producer','candidate'):
 assert sha(pathlib.Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.run(cmd,input=b,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True,timeout=120).stdout
def read_ivf(path):
 b=path.read_bytes();assert b[:4]==b'DKIF';p=32;rows=[]
 while p<len(b):
  n,t=struct.unpack_from('<IQ',b,p);assert p+12+n<=len(b) and n>0;rows.append((t,b[p+12:p+12+n]));p+=12+n
 return b[:32],rows
def write_ivf(path,h,rows):
 h=bytearray(h);struct.pack_into('<I',h,24,len(rows));path.write_bytes(h+b''.join(struct.pack('<IQ',len(x),t)+x for t,x in rows))
def records(rows):return b''.join(struct.pack('<I',len(x))+x for x in rows)
cases=[];rejected=[]
with tempfile.TemporaryDirectory() as d:
 d=pathlib.Path(d);s=d/'s.ivf';t=d/'t.ivf';u=d/'u.ivf';log=str(d/'p')
 for wh in ('160x120','192x144','320x240'):
  common=[gen,'-v','error','-f','lavfi','-i','testsrc2=s='+wh+':r=25','-frames:v','100','-c:v','libvpx-vp9','-b:v','100k','-lag-in-frames','25','-auto-alt-ref','1','-deadline','good','-cpu-used','2','-g','60','-passlogfile',log]
  run(common+['-pass','1','-f','null','/dev/null','-y']);run(common+['-pass','2','-f','ivf',str(s),'-y'])
  h,orig=read_ivf(s);rows=[];merged=0;hidden=0
  for ts,b in orig:
   m=b[-1];w=((m>>3)&3)+1;c=(m&7)+1;idx=2+w*c
   if m&224==192 and len(b)>=idx and b[-idx]==m:
    pos=0;parts=[]
    for i in range(c):
     n=int.from_bytes(b[-idx+1+i*w:-idx+1+(i+1)*w],'little');parts.append(b[pos:pos+n]);pos+=n
    assert pos==len(b)-idx and len(parts)>1
    assert all(x[0]&0xf0==0x80 and not x[0]&2 and not x[0]&8 for x in parts[:-1])
    hidden+=len(parts)-1;merged+=1;rows.extend((ts,x) for x in parts)
    last_hidden=parts[0];last_super=b
   else:rows.append((ts,b))
  assert merged>0 and hidden>0
  write_ivf(t,h,rows)
  run([ff,'-v','error','-i',str(t),'-c','copy','-bsf:v','vp9_superframe','-f','ivf',str(u),'-y'])
  _,ref=read_ivf(u);assert ref==orig
  q=run([fm,'vp9-superframe-merge'],records([x for _,x in rows]));assert q==records([x for _,x in ref])
  cases.append(dict(shape=wh,merged=merged,hidden=hidden,payload_bytes=sum(len(x) for _,x in ref),shown=len(ref),sha=sha(q)))
 for inp,why in [(records([last_hidden]),'dangling_hidden'),(records([last_hidden]*8),'too_many'),(records([last_super]),'already_indexed'),(records([b'\x00\x01']),'marker'),(b'\x01\0\0','truncated')]:
  r=subprocess.run([fm,'vp9-superframe-merge'],input=inp,capture_output=True,timeout=10);assert r.returncode and not r.stdout;rejected.append(why)
 print(json.dumps(dict(passed=len(cases),cases=cases,rejected=rejected)))
