"""Pinned FFmpeg9.1 AVrp D/E and 012v D. Synthetic packet/raster exactness; AVI fixture only."""
import argparse,hashlib,json,random,struct,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
def run(c,b=None,ok=True):
 r=subprocess.run(c,input=b,capture_output=True,timeout=60)
 if ok:assert not r.returncode,(c,r.stderr[:1000])
 else:assert r.returncode and not r.stdout,(c,r.returncode)
 return r.stdout
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
def avi(w,h,fmt,packet):
 tag={'avrp':b'AVrp','012v':b'012v'}[fmt]
 def ck(t,b):return t+struct.pack('<I',len(b))+b+b'\0'*(len(b)%2)
 def ls(t,b):return ck(b'LIST',t+b)
 avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(packet),w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',tag,0,0,0,0,1,25,0,1,len(packet),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,32,tag,len(packet),0,0,0,0)
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',packet)))
def cmd(action,fmt,w,h,pix='rgb48le'):return [a.candidate,'video-'+action,fmt,pix,str(w),str(h)]
common=[a.ffmpeg,'-nostdin','-v','error','-xerror']
cases=[];reject=[]
with tempfile.TemporaryDirectory() as td:
 path=Path(td)/'sample.avi'
 for fmt in ('avrp',):
  for w,h in [(1,1),(3,7),(63,4),(64,3),(65,2),(127,6),(128,4),(129,7),(1920,3),(320,240)]:
   for pat in ('gradient','noise','ends'):
    n=w*h;r=random.Random(52000+w+h)
    v=[(i*53+c*113)%1024 if pat=='gradient' else (0,1,1022,1023)[(i+c)%4] if pat=='ends' else r.randrange(1024) for c in range(3) for i in range(n)]
    # v planes are G, B, R.
    planar=struct.pack('<'+'H'*(n*3),*v)
    packed=struct.pack('<'+'H'*(n*3),*(v[(c+2)%3*n+i]<<6 for i in range(n) for c in range(3)))
    ref=run(common+['-f','rawvideo','-s',f'{w}x{h}','-pix_fmt','gbrp10le','-i','pipe:','-frames:v','1','-c:v',fmt,'-f','rawvideo','pipe:'],planar)
    enc=run(cmd('encode',fmt,w,h),packed)
    assert enc==ref
    assert run(cmd('decode',fmt,w,h),ref)==packed
    env=avi(w,h,fmt,enc)
    probes=json.loads(run([a.ffprobe,'-v','error','-show_streams','-of','json','pipe:'],env))['streams'][0]
    assert (probes['codec_name'],probes['pix_fmt'],probes['width'],probes['height'])==(fmt,'gbrp10le',w,h)
    assert run(common+['-i','pipe:','-frames:v','1','-pix_fmt','gbrp10le','-f','rawvideo','pipe:'],env)==planar
    cases.append(dict(codec=fmt,w=w,h=h,pattern=pat,packet_sha=sha(enc),raw_sha=sha(packed),packet_bytes=len(enc)))
    for what,b,action in [('truncated',enc[:-1],'decode'),('trailing',enc+b'\0','decode'),('raw-unquantized',bytes([packed[0]|1])+packed[1:],'encode')]:
     run(cmd(action,fmt,w,h),b,False);reject.append([fmt,w,h,pat,what])
    b=bytearray(enc);b[0]|=1;run(cmd('decode',fmt,w,h),bytes(b),False);reject.append([fmt,w,h,pat,'reserved bits'])
    if w%64:
     b=bytearray(enc);b[w*4]=1;run(cmd('decode',fmt,w,h),bytes(b),False);reject.append([fmt,w,h,pat,'stride pad'])
  for w,h,pix in [(0,1,'rgb48le'),(4097,1,'rgb48le'),(2,2,'rgb24')]:
   run(cmd('decode',fmt,w,h,pix),b'',False);reject.append([fmt,w,h,pix])
# 012v one tight complete six-pixel group per 16 bytes.
for w,h in [(6,1),(12,2),(48,4),(60,11),(1920,3),(2046,7)]:
 for pat in ('gradient','noise','ends'):
  n=w*h;r=random.Random(w+h+53);v=[(i*53+7)%1024 if pat=='gradient' else [0,1,1022,1023][i%4] if pat=='ends' else r.randrange(1024) for i in range(n*2)]
  lane=[]
  for i in range(n//6):
   y=v[i*6:i*6+6];u=v[n+i*3:n+i*3+3];z=v[n+n//2+i*3:n+n//2+i*3+3]
   lane += [u[0],y[0],z[0],y[1],u[1],y[2],z[1],y[3],u[2],y[4],z[2],y[5]]
  packet=b''.join(struct.pack('<I',lane[i]|lane[i+1]<<10|lane[i+2]<<20) for i in range(0,len(lane),3))
  planar=struct.pack('<'+'H'*len(v),*v)
  env=avi(w,h,'012v',packet)
  probes=json.loads(run([a.ffprobe,'-v','error','-show_streams','-of','json','pipe:'],env))['streams'][0]
  assert (probes['codec_name'],probes['pix_fmt'],probes['width'],probes['height'])==('012v','yuv422p16le',w,h)
  oracle=run(common+['-i','pipe:','-frames:v','1','-pix_fmt','yuv422p16le','-f','rawvideo','pipe:'],env)
  assert oracle==struct.pack('<'+'H'*len(v),*(x<<6 for x in v))
  dec=cmd('decode','012v',w,h,'yuv422p10le')
  assert run(dec,packet)==planar
  cases.append(dict(codec='012v',w=w,h=h,pattern=pat,packet_sha=sha(packet),raw_sha=sha(planar),packet_bytes=len(packet)))
  for reason,other in [('truncated',packet[:-1]),('trailing',packet+b'\0'),('reserved',packet[:3]+bytes([packet[3]|128])+packet[4:])]:
   run(dec,other,False);reject.append(['012v',w,h,pat,reason])
for w,h,pix in [(1,2,'yuv422p10le'),(7,1,'yuv422p10le'),(0,1,'yuv422p10le'),(6,1,'rgb48le')]:
 run(cmd('decode','012v',w,h,pix),b'',False);reject.append(['012v',w,h,pix])
run(cmd('encode','012v',6,1,'yuv422p10le'),bytes(24),False);reject.append(['012v','unsupported encoder'])
print(json.dumps(dict(profile='AVrp padded RGB10 LE D/E, RGB48LE upper ten bits; 012v tight six-pixel LE YUV422P10 decode, exact FFmpeg16-bit output after shift',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,positive=len(cases),reject_count=len(reject),cases=cases,rejected=reject),indent=2))
