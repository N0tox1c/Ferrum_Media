"""FFmpeg9.1 exact 8BPS 24/32-bit independent planar RLE decode."""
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
def packet(rows):return b''.join(struct.pack('>H',len(b)) for b,_ in rows)+b''.join(b for b,_ in rows)
def make_row(w,y,plane,pat):
 r=random.Random(y*37+plane*103+w);codes=bytearray();pixels=bytearray();left=w
 while left:
  if pat=='runs' or (pat=='mixed' and r.randrange(2)==0 and left>=2):
   n=min(left,128 if pat=='runs' else r.randrange(2,129));v=r.randrange(256)
   codes.extend(bytes([0,v]) if n==1 else bytes([257-n,v]));pixels.extend([v]*n)
  else:
   n=min(left,128 if pat=='literal' else r.randrange(1,129));v=bytes(r.randrange(256) for _ in range(n));codes.append(n-1);codes.extend(v);pixels.extend(v)
  left-=n
 return bytes(codes),bytes(pixels)
def mov_packet(base,wire):
 at=base.index(b'mdat')+4;mdat_length=int.from_bytes(base[at-8:at-4],'big')
 assert mdat_length>=8
 old_end=at+mdat_length-8
 mov=bytearray(base)
 if len(wire)>old_end-at:
  extra=len(wire)-(old_end-at)
  mov[old_end:old_end]=bytes(extra)
  mov[at-8:at-4]=(mdat_length+extra).to_bytes(4,'big')
 i=mov.index(b'stsd')+12;mov[i+4:i+8]=b'8BPS'
 j=mov.index(b'stsz')+8
 mov[at:at+len(wire)]=wire;mov[j:j+4]=len(wire).to_bytes(4,'big')
 return mov
cases=[];reject=0
with tempfile.TemporaryDirectory() as d:
 tmp=Path(d)/'8bps.mov'
 for w,h in [(1,1),(3,5),(8,8),(127,4),(128,4),(129,7),(259,13)]:
  for pix,planes,meta_fmt in [('rgb24',3,'gbrp'),('rgba',4,'gbrap')]:
   run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc=size={w}x{h}','-frames:v','1','-pix_fmt',pix,'-c:v','rawvideo','-threads','1','-y',str(tmp)])
   base=tmp.read_bytes()
   for pat in ('runs','literal','mixed'):
    rows=[make_row(w,y,i,pat) for i in range(planes) for y in range(h)]
    wire=packet(rows);tmp.write_bytes(mov_packet(base,wire))
    meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height,pix_fmt','-show_data_hash','SHA256','-of','json',str(tmp)]))
    st=meta['streams'][0]
    assert (st['codec_name'],st['width'],st['height'],st['pix_fmt'])==('8bps',w,h,meta_fmt) and meta['packets'][0]['data_hash']=='SHA256:'+sha(wire)
    raw=run([a.ffmpeg,'-v','error','-xerror','-i',str(tmp),'-frames:v','1','-pix_fmt',pix,'-f','rawvideo','pipe:1'])
    expected=bytes(rows[i*h+y][1][x] for y in range(h) for x in range(w) for i in range(planes))
    assert raw==expected
    cmd=[a.candidate,'video-decode','8bps',pix,str(w),str(h)]
    assert run(cmd,wire)==raw
    pos=2*h*planes
    for bad in [wire[:-1],wire+b'0',b'\0\0'+wire[2:],b'\xff\xff'+wire[2:],wire[:pos]+b'\x80'+wire[pos+1:]]:
     run(cmd,bad,True);reject+=1
    run([a.candidate,'video-decode','8bps','gray',str(w),str(h)],wire,True);reject+=1
    cases.append(dict(w=w,h=h,pix=pix,pat=pat,wire=sha(wire),raw=sha(raw)))
print(json.dumps(dict(profile='QuickTime 8BPS 24/32-bit R/G/B/A planar PackBits; exact rows, RGB24/RGBA8, 1..4096, no paletted mode or no-op',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
