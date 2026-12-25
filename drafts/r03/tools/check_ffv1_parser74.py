"""FFV1 configured v3 picture key and slice envelope vs independent FFprobe."""
import argparse,hashlib,json,struct,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(cmd,input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
def crc(b):
 r=0
 for v in b:
  r^=v<<24
  for _ in range(8):r=((r<<1)^(0x04c11db7 if r&0x80000000 else 0))&0xffffffff
 return r
def sizes(b,slices,ec):
 foot=8 if ec else 3;at=len(b);out=[]
 for _ in range(slices):
  n=int.from_bytes(b[at-foot:at-foot+3],'big');start=at-foot-n;assert n>=2 and start>=0
  if ec:assert b[at-5]==0 and crc(b[start:at])==0
  out.append(n);at=start
 assert at==0;return list(reversed(out))
cases=[];reject=[];saved={}
with tempfile.TemporaryDirectory() as td:
 path=Path(td)/'test.avi'
 for w,h in ((64,48),(96,96),(128,96)):
  for slices in (1,4,6,9,16):
   for ec in (0,1):
    for coder in ('range_def','rice'):
     raw=bytes((17+i*31+i//w*7)%256 for i in range(w*h*3//2*5))
     run([a.ffmpeg,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:0','-frames:v','5','-c:v','ffv1','-level','3','-coder',coder,'-slicecrc',str(ec),'-slices',str(slices),'-g','3','-threads','1','-y',str(path)],raw)
     info=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=size,pos,flags,data_hash:stream=codec_name,width,height','-show_data_hash','SHA256','-of','json',str(path)]))
     st=info['streams'][0];assert (st['codec_name'],st['width'],st['height'])==('ffv1',w,h)
     wire=path.read_bytes();assert len(info['packets'])==5;inp=b'';exp=b'';keys=[]
     for i,q in enumerate(info['packets']):
      off,n=int(q['pos']),int(q['size']);v=wire[off:off+n];assert q['data_hash']=='SHA256:'+sha(v)
      key=q['flags']=='K__';assert key or q['flags']=='___';keys.append(int(key))
      assert int.from_bytes(v[:2],'big')<0xff00 and (int.from_bytes(v[:2],'big')>=0x7f80)==key
      ss=sizes(v,slices,ec);inp+=struct.pack('<I',n)+v;exp+=struct.pack('<IBB',n,int(key),slices)+struct.pack('<'+'I'*slices,*ss)+v
     assert keys==[1,0,0,1,0],keys
     dec=run([a.ffmpeg,'-v','error','-xerror','-err_detect','explode','-i',str(path),'-pix_fmt','yuv420p','-f','rawvideo','pipe:1']);assert dec==raw
     got=run([a.candidate,'ffv1-parse74',str(slices),str(ec)],inp);assert got==exp
     cases.append([w,h,slices,ec,coder,keys,sha(got)]);saved[(slices,ec)]=v
b=saved[4,1];v=saved[1,0]
def pack(x):return struct.pack('<I',len(x))+x
for label,s,e,vv in [('empty',4,1,b''),('zero-slices',0,1,pack(b)),('too-many',65,1,pack(b)),('wrong-count',1,1,pack(b)),('wrong-ec',4,0,pack(b)),('truncated',4,1,pack(b[:-1])),('crc',4,1,pack(b[:-1]+bytes([b[-1]^1]))),('size',4,1,pack(b[:-8]+bytes(3)+b[-5:])),('status',4,1,pack(b[:-5]+b'\1'+b[-4:])),('prefix',1,0,pack(b'\xff\xff'+v[2:])),('footer',1,0,pack(v[:-3]+b'\0\0\0')),('tail',4,1,pack(b)+b'x')]:
 r=subprocess.run([a.candidate,'ffv1-parse74',str(s),str(e)],input=vv,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append(label)
print(json.dumps(dict(profile='configured packet-aligned FFV1 v3 first range-coded key flag, caller-supplied slice count/EC, reverse 24-bit footer extents and optional CRC/error_status; both inter and key; no entropy or geometry/config parser',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
