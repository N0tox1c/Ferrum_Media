"""One independent ZMBV v0.1 intra keyframe: FFmpeg 9.1 cross-read both ways.
AVI envelope is solely a test fixture transport, not a container claim.
"""
import argparse,hashlib,json,subprocess,tempfile,struct,math
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
def run(c,b=None,ok=True):
 r=subprocess.run(c,input=b,capture_output=True,timeout=90)
 if ok:assert r.returncode==0,(c,r.stderr.decode(errors='replace'))
 else:assert r.returncode and not r.stdout,(c,r.returncode)
 return r.stdout
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
def wrap(w,h,packet):
 def ck(t,b):return t+struct.pack('<I',len(b))+b+(bytes(1) if len(b)%2 else b'')
 def ls(t,b):return ck(b'LIST',t+b)
 avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(packet),w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',b'ZMBV',0,0,0,0,1,25,0,1,len(packet),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,32,b'ZMBV',w*h*4,0,0,0,0)
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',packet)))
cases=[];rejected=[]
with tempfile.TemporaryDirectory() as td:
 f=Path(td)/'sample.avi'
 for w,h in [(7,5),(16,16),(64,48),(320,240)]:
  for pattern in ('gradient','bars','noise'):
   import random
   r=random.Random(1376+w+h)
   raw=bytes((18+x*140//w+y*35//h+c*25 if pattern=='gradient' else [60,130,190,90][x*4//w]+c*12 if pattern=='bars' else r.randrange(256))for y in range(h)for x in range(w)for c in range(3))
   wire=b''.join(raw[i:i+3]+b'\xff'for i in range(0,len(raw),3))
   run([a.ffmpeg,'-v','error','-f','rawvideo','-pix_fmt','bgr0','-s',f'{w}x{h}','-i','pipe:0','-frames:v','1','-c:v','zmbv','-threads','1','-y',str(f)],wire)
   probes=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-of','json',str(f)]));stream=probes['streams'][0];assert stream['codec_name']=='zmbv' and stream['pix_fmt']=='bgr0' and (stream['width'],stream['height'])==(w,h)
   assert len(probes['packets'])==1;q=probes['packets'][0];ref=f.read_bytes()[int(q['pos']):int(q['pos'])+int(q['size'])]
   dec=[a.candidate,'video-decode','zmbv','bgr24',str(w),str(h)];enc=[a.candidate,'video-encode','zmbv','bgr24',str(w),str(h)]
   reference=run([a.ffmpeg,'-v','error','-i',str(f),'-pix_fmt','bgr24','-f','rawvideo','pipe:1'])
   assert run(dec,ref)==reference==raw
   ours=run(enc,raw);g=Path(td)/'native.avi';g.write_bytes(wrap(w,h,ours));ff=run([a.ffmpeg,'-v','error','-xerror','-i',str(g),'-pix_fmt','bgr24','-f','rawvideo','pipe:1'])
   assert run(dec,ours)==ff==raw
   cases.append(dict(width=w,height=h,pattern=pattern,bytes=len(raw),native_bytes=len(ours),reference_bytes=len(ref),native_sha256=sha(ours),reference_sha256=sha(ref)))
   if w==64 and pattern=='gradient':
    delta=bytes([0])+ref[1:];bad_version=ref[:2]+b'\2'+ref[3:];bad_format=ref[:4]+b'\4'+ref[5:]
    import zlib
    final=ref[:7]+zlib.compress(wire)
    for why,b,cmd in [('truncate',ref[:-1],dec),('trailing',ref+b'\0',dec),('delta',delta,dec),('version',bad_version,dec),('format',bad_format,dec),('final-member',final,dec),('wrong-shape',ref,[a.candidate,'video-decode','zmbv','bgr24','32',str(h)]),('short-rgb',raw[:-1],enc)]:
     run(cmd,bytes(b),False);rejected.append(why)
print(json.dumps(dict(profile='ZMBV v0.1 independent BGRX wire keyframe, exact BGR24 output, zlib sync flush',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases,rejected=rejected)))
