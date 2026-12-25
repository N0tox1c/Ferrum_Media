"""FFmpeg9.1 exact both ways. r10k tight / r210 zero-padded 64-pixel rows.
Native surface RGB48LE stores exact 10-bit component <<6, never quantizes.
Reference planar GBRP10LE normalized by reordering+bitshift only.
AVI is only a fixture envelope, not a native AVI claim.
"""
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
 tag=b'R10k' if fmt=='r10k' else b'r210'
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
 for fmt in ('r210','r10k'):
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
    b=bytearray(enc);b[0 if fmt=='r210' else 3]|=(128 if fmt=='r210' else 1);run(cmd('decode',fmt,w,h),bytes(b),False);reject.append([fmt,w,h,pat,'reserved bits'])
    if fmt=='r210' and w%64:
     b=bytearray(enc);b[w*4]=1;run(cmd('decode',fmt,w,h),bytes(b),False);reject.append([fmt,w,h,pat,'stride pad'])
  for w,h,pix in [(0,1,'rgb48le'),(4097,1,'rgb48le'),(2,2,'rgb24')]:
   run(cmd('decode',fmt,w,h,pix),b'',False);reject.append([fmt,w,h,pix])
print(json.dumps(dict(profile='r210 padded and r10k tight, BE RGB10 packed D/E, RGB48LE aligned carrier',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,positive=len(cases),reject_count=len(reject),cases=cases,rejected=reject),indent=2))
