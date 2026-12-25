"""HAP Q Alpha texture extraction; generated MOV samples, independent FFmpeg BSF."""
import argparse,hashlib,itertools,json,struct,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(cmd,input=b,stderr=subprocess.PIPE,timeout=30)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
def section(t,b,ext=False):return (bytes(3)+bytes([t])+struct.pack('<I',len(b)) if ext else len(b).to_bytes(3,'little')+bytes([t]))+b
def varint(n):return bytes([128|(n&127)])+varint(n>>7) if n>=128 else bytes([n])
def payload(n,mode):
 if mode==0:return bytes((i*37+9)%251 for i in range(n))
 if mode==1:
  w=(n.bit_length()+7)//8
  head=bytes([(n-1)<<2]) if n<=60 else bytes([(59+w)<<2])+(n-1).to_bytes(w,'little')
  return varint(n)+head+payload(n,0)
 # Literal plus overlapping copy operations; exercise all three copy offsets.
 b=bytearray(varint(n)+b'\0\x59');left=n-1;i=0
 while left:
  k=1+i%3;n0=min(left,11 if k==1 else 64)
  if k==1 and n0<4:k=2
  b.append(((n0-(4 if k==1 else 1))<<2)|k);b.extend((1).to_bytes({1:1,2:2,3:4}[k],'little'));left-=n0;i+=1
 return bytes(b)
cases=[];reject=[]
with tempfile.TemporaryDirectory() as td:
 tmp=Path(td)/'sample.mov'
 for w,h in [(8,8),(13,11),(20,12),(64,32)]:
  run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc=size={w}x{h}','-frames:v','1','-pix_fmt','rgb24','-c:v','rawvideo','-threads','1','-y',str(tmp)])
  base=tmp.read_bytes();assert base.count(b'raw ')==base.count(b'stsz')==base.count(b'mdat')==1
  for mode0,mode1 in itertools.product(range(3),repeat=2):
   parts=[section(t|(0xb0 if mode else 0xa0),payload(((w+3)//4)*((h+3)//4)*s,mode)) for (t,s),mode in zip(((15,16),(1,8)),(mode0,mode1))]
   wire=section(13,b''.join(parts))
   mov=bytearray(base.replace(b'raw ',b'HapM'));m=base.index(b'mdat')+4;j=base.index(b'stsz')+8
   assert int.from_bytes(base[j:j+4],'big')>=len(wire)
   mov[m:m+len(wire)]=wire;mov[j:j+4]=len(wire).to_bytes(4,'big');tmp.write_bytes(mov)
   meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height','-show_data_hash','SHA256','-of','json',str(tmp)]))
   st=meta['streams'][0];assert (st['codec_name'],st['width'],st['height'])==('hap',w,h) and len(meta['packets'])==1 and meta['packets'][0]['data_hash']=='SHA256:'+sha(wire)
   decoded=run([a.ffmpeg,'-v','error','-xerror','-i',str(tmp),'-frames:v','1','-pix_fmt','rgba','-f','rawvideo','pipe:1']);assert len(decoded)==w*h*4
   for i,tex in enumerate(('color','alpha')):
    ref=run([a.ffmpeg,'-v','error','-i',str(tmp),'-map','0:v','-c','copy','-bsf:v','hapqa_extract=texture='+tex,'-f','data','pipe:1'])
    got=run([a.candidate,'hapqa-extract67',tex,str(w),str(h)],wire)
    assert got==ref==parts[i],(w,h,mode0,mode1,tex,len(got),len(ref))
    cases.append([w,h,mode0,mode1,tex,sha(ref)])
 c=section(0xaf,b'x'*16);al=section(0xa1,b'y'*8)
 for why,b in [('empty',b''),('extended',section(13,c+al,True)),('extended-child',section(13,section(0xaf,b'x'*16,True)+al)),('reversed',section(13,al+c)),('trailer',section(13,c+al)+b'0'),('container',section(14,c+al)),('missing',section(13,c)),('twice',section(13,c+c)),('third',section(13,c+al+c)),('trunc',section(13,c+al[:-1])),('format',section(13,c+section(0xae,b'y'*8))),('table',section(13,c+section(0xc1,b'y'*8))),('raw-length',section(13,c+section(0xa1,b'y'*7))),('snappy-short',section(13,c+section(0xb1,b'\x08\x0d\x01'))),('snappy-window',section(13,c+section(0xb1,b'\x08\x00z\x0d\x02'))),('snappy-length',section(13,c+section(0xb1,b'\x09\x00z\x0d\x01'))),('snappy-trailing',section(13,c+section(0xb1,payload(8,2)+b'\0'))),('giant',b'\0\0\0\x0d'+b'\xff'*4),('empty-child',section(13,c+b'\0\0\0\xa1'+bytes(4)))]:
  for tex in ('color','alpha'):
   r=subprocess.run([a.candidate,'hapqa-extract67',tex,'4','4'],input=b,capture_output=True,timeout=10);assert r.returncode and not r.stdout,why;reject.append([why,tex])
print(json.dumps(dict(profile='HapM single dual texture BC3-YCoCg + BC4 alpha, raw or raw-Snappy, short sections, color then alpha, 1..4096 dimensions; no extended headers, chunk tables or full decode',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
