"""FFmpeg9.1 exact scaled YCoCg-BC3 HapY and dual BC3/BC4 HapM decode."""
import argparse,hashlib,itertools,json,random,struct,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for v in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+v,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
def run(cmd,b=b'',reject=False):
 r=subprocess.run(cmd,input=b,capture_output=True,timeout=60)
 assert ((r.returncode!=0 and not r.stdout) if reject else r.returncode==0),(cmd,r.stderr[:450])
 return r.stdout
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
for v,t in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((t+' version 9.1 ').encode())
def section(t,b):return len(b).to_bytes(3,'little')+bytes([t])+b
def varint(n):return bytes([128|(n&127)])+varint(n>>7) if n>=128 else bytes([n])
def payload(n,mode,seed,alpha=False):
 if mode in (0,1):
  r=random.Random(seed);b=bytes(r.randrange(256) for _ in range(n))
  if mode==0:return b
  w=((n-1).bit_length()+7)//8
  head=bytes([(n-1)<<2]) if n<=60 else bytes([(59+w)<<2])+(n-1).to_bytes(w,'little')
  return varint(n)+head+b
 b=bytearray(varint(n)+b'\0\x59');left=n-1;i=0
 while left:
  k=1+i%3;n0=min(left,11 if k==1 else 64)
  if k==1 and n0<4:k=2
  b.append(((n0-(4 if k==1 else 1))<<2)|k);b.extend((1).to_bytes({1:1,2:2,3:4}[k],'little'));left-=n0;i+=1
 return bytes(b)
cases=[];reject=0
with tempfile.TemporaryDirectory() as d:
 tmp=Path(d)/'hap.mov'
 for w,h in [(8,8),(13,11),(20,12),(64,32)]:
  run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc=size={w}x{h}','-frames:v','1','-pix_fmt','rgb24','-c:v','rawvideo','-threads','1','-y',str(tmp)])
  base=tmp.read_bytes();blocks=((w+3)//4)*((h+3)//4)
  cmd=[a.candidate,'video-decode','hap','rgba',str(w),str(h)]
  for tag,modes in [(b'HapY',[(m,None) for m in range(3)]),(b'HapA',[(m,None) for m in range(3)]),(b'HapM',itertools.product(range(3),repeat=2))]:
   for mc,ma in modes:
    c=section((1 if tag==b'HapA' else 15)|(0xb0 if mc else 0xa0),payload(blocks*(8 if tag==b'HapA' else 16),mc,w*h))
    al=section(1|(0xb0 if ma else 0xa0),payload(blocks*8,ma,w*h+1)) if ma is not None else None
    wire=c if al is None else section(13,c+al)
    mov=bytearray(base.replace(b'raw ',tag));at=base.index(b'mdat')+4;j=base.index(b'stsz')+8
    assert int.from_bytes(base[j:j+4],'big')>=len(wire)
    mov[at:at+len(wire)]=wire;mov[j:j+4]=len(wire).to_bytes(4,'big');tmp.write_bytes(mov)
    meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height','-show_data_hash','SHA256','-of','json',str(tmp)]))
    assert meta['streams'][0]['codec_name']=='hap' and meta['packets'][0]['data_hash']=='SHA256:'+sha(wire)
    raw=run([a.ffmpeg,'-v','error','-xerror','-i',str(tmp),'-frames:v','1','-pix_fmt','rgba','-f','rawvideo','pipe:1'])
    got=run(cmd,wire)
    assert got==raw,(w,h,tag,mc,ma,[(i,x,y) for i,(x,y) in enumerate(zip(got,raw)) if x!=y][:24])
    assert ma is not None or raw[3::4]==bytes([255])*w*h
    if tag==b'HapA':assert raw[0::4]==raw[1::4]==raw[2::4]
    for bad in [wire[:-1],wire+b'0',section(0xcf,bytes(blocks*16)),section(0xbf,b'\x08\x0d\x01')]+([] if al is None else [section(13,al+c),section(13,c),section(13,c+al+al),section(13,c+section(0xa1,bytes(blocks*8-1)))]):
     run(cmd,bad,True);reject+=1
    cases.append(dict(w=w,h=h,tag=tag.decode(),color_mode=mc,alpha_mode=ma,wire=sha(wire),raw=sha(raw)))
print(json.dumps(dict(profile='HapY/HapM scaled YCoCg-BC3 plus optional BC4 alpha and HapA grayscale, short sections raw / single Snappy; no chunk table',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
