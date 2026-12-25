"""FFmpeg9.1 exact QuickDraw PICT v2 DirectBitsRect RGB/ARGB PackBits."""
import argparse,hashlib,json,random,struct,subprocess,tempfile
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
def rect(w,h):return struct.pack('>HHHH',0,0,h,w)
def pict(w,h,c,pattern):
 r=random.Random(w*h*c);ext=struct.pack('>III',0xfffe0000,72<<16,72<<16)+rect(w,h)+bytes(4)
 head=struct.pack('>H',0)+rect(w,h)+b'\x00\x11\x02\xff'+b'\x0c\x00'+ext
 d=bytes(4)+struct.pack('>H',0x8000|4*w)+rect(w,h)+struct.pack('>HHIIIHHHHIII',0,4,0,72<<16,72<<16,16,32,c,8,0,0,0)
 d+=rect(w,h)*2+bytes(2)
 body=bytearray();expected=bytearray()
 for y in range(h):
  raw=bytearray();coded=bytearray()
  while len(raw)<w*c:
   repeat=pattern=='repeat' or pattern=='mixed' and r.randrange(2)==0
   n=min(w*c-len(raw),128 if pattern!='mixed' else r.randrange(1,129))
   if repeat and n>1:
    v=r.randrange(256);coded.extend([257-n,v]);raw.extend([v]*n)
   else:
    v=bytes(r.randrange(256) for _ in range(n));coded.append(n-1);coded.extend(v);raw.extend(v)
  body.extend(struct.pack('>H',len(coded))+coded)
  for x in range(w):
   expected.extend([raw[x],raw[w+x],raw[2*w+x]] if c==3 else [raw[w+x],raw[2*w+x],raw[3*w+x],raw[x]])
 p=head+b'\x00\x9a'+d+body
 if len(p)%2:p+=b'\0'
 p+=b'\x00\xff';return p,bytes(expected)
def embed(base,p):
 at=base.index(b'mdat')+4;size=int.from_bytes(base[at-8:at-4],'big');oldend=at+size-8
 mov=bytearray(base.replace(b'raw ',b'qdrw'))
 if len(p)>oldend-at:
  d=len(p)-(oldend-at);mov[oldend:oldend]=bytes(d);mov[at-8:at-4]=(size+d).to_bytes(4,'big')
 j=mov.index(b'stsz')+8;mov[at:at+len(p)]=p;mov[j:j+4]=len(p).to_bytes(4,'big')
 return mov
cases=[];reject=0
with tempfile.TemporaryDirectory() as d:
 tmp=Path(d)/'qdraw.mov'
 for w,h in [(63,1),(64,3),(127,4),(128,5),(129,7),(640,360)]:
  run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc=size={w}x{h}','-frames:v','1','-pix_fmt','rgb24','-c:v','rawvideo','-threads','1','-y',str(tmp)])
  base=tmp.read_bytes()
  for c,pix,native in [(3,'rgb24','rgb24'),(4,'rgba','argb')]:
   for pattern in ('repeat','literal','mixed'):
    packet,expected=pict(w,h,c,pattern);tmp.write_bytes(embed(base,packet))
    meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height,pix_fmt','-show_data_hash','SHA256','-of','json',str(tmp)]))
    st=meta['streams'][0]
    assert (st['codec_name'],st['width'],st['height'],st['pix_fmt'])==('qdraw',w,h,native) and meta['packets'][0]['data_hash']=='SHA256:'+sha(packet)
    raw=run([a.ffmpeg,'-v','error','-xerror','-i',str(tmp),'-frames:v','1','-pix_fmt',pix,'-f','rawvideo','pipe:1'])
    assert raw==expected
    cmd=[a.candidate,'video-decode','qdraw',pix,str(w),str(h)]
    assert run(cmd,packet)==raw
    for bad in [packet[:-1],packet+b'0',packet[:40]+b'\x00\x9b'+packet[42:],packet[:58]+b'\x00\x03'+packet[60:],packet[:110]+b'\x00\x01'+packet[112:],packet[:112]+b'\x80'+packet[113:]]:
     run(cmd,bad,True);reject+=1
    run([a.candidate,'video-decode','qdraw','gray',str(w),str(h)],packet,True);reject+=1
    cases.append(dict(w=w,h=h,pix=pix,pattern=pattern,packet=sha(packet),raw=sha(raw)))
print(json.dumps(dict(profile='Apple QuickDraw PICT v2 DirectBitsRect packType4 RGB/ARGB planar PackBits, canonical RGB24/RGBA8, full frame only',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
