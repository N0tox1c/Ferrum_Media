"""One independent Cinepak RGB24 intra picture: FFmpeg 9.1 cross-read both ways.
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
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',b'cvid',0,0,0,0,1,25,0,1,len(packet),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,24,b'cvid',w*h*3,0,0,0,0)
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',packet)))
cases=[];rejected=[]
with tempfile.TemporaryDirectory() as td:
 f=Path(td)/'sample.avi'
 for w,h in [(16,16),(32,24),(64,48),(128,96)]:
  for pattern in ('gradient','bars'):
   raw=bytes((18+x*140//w+y*35//h+c*25 if pattern=='gradient' else [60,130,190,90][x*4//w]+c*12) for y in range(h) for x in range(w) for c in range(3))
   cmd=[a.ffmpeg,'-v','error','-f','rawvideo','-pix_fmt','rgb24','-s',f'{w}x{h}','-i','-','-frames:v','1','-c:v','cinepak','-threads','1','-y',str(f)]
   run(cmd,raw)
   probes=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-of','json',str(f)]));stream=probes['streams'][0];assert stream['codec_name']=='cinepak' and (stream['width'],stream['height'])==(w,h)
   assert len(probes['packets'])==1; q=probes['packets'][0];ref=f.read_bytes()[int(q['pos']):int(q['pos'])+int(q['size'])]
   dec=[a.candidate,'video-decode','cinepak','rgb24',str(w),str(h)];enc=[a.candidate,'video-encode','cinepak','rgb24',str(w),str(h)]
   reference=run([a.ffmpeg,'-v','error','-i',str(f),'-pix_fmt','rgb24','-f','rawvideo','-'])
   assert run(dec,ref)==reference
   ours=run(enc,raw);f.write_bytes(wrap(w,h,ours));ff=run([a.ffmpeg,'-v','error','-xerror','-i',str(f),'-pix_fmt','rgb24','-f','rawvideo','-'])
   assert run(dec,ours)==ff and len(ff)==len(raw)
   peak=max(abs(x-y)for x,y in zip(raw,ff));rms=math.sqrt(sum((x-y)**2 for x,y in zip(raw,ff))/len(raw));assert rms<=35,(w,h,pattern,peak,rms)
   cases.append(dict(width=w,height=h,pattern=pattern,bytes=len(raw),native_bytes=len(ours),reference_bytes=len(ref),peak=peak,rms=rms,native_sha256=sha(ours),reference_sha256=sha(ref)))
   if w==64 and pattern=='gradient':
    inter=bytearray(ref);inter[10]=0x11
    bad_id=bytearray(ref);bad_id[22:24]=b'\x21\x00'
    bad_strips=bytearray(ref);bad_strips[9]=2
    for why,b,cmd in [('truncate',ref[:-1],dec),('trailing',ref+b'\0',dec),('inter',inter,dec),('selective-codebook',bad_id,dec),('strip-count',bad_strips,dec),('geometry',ref,[a.candidate,'video-decode','cinepak','rgb24','32',str(h)]),('short-rgb',raw[:-1],enc)]:
     run(cmd,bytes(b),False);rejected.append(why)
print(json.dumps(dict(profile='Cinepak RGB24 standalone single strip intra full codebooks',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases,rejected=rejected)))
