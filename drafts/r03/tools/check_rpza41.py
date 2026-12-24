"""One independent RPZA RGB555 intra picture: FFmpeg 9.1 cross-read both ways.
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
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',b'rpza',0,0,0,0,1,25,0,1,len(packet),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,16,b'rpza',w*h*2,0,0,0,0)
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',packet)))
cases=[];rejected=[]
with tempfile.TemporaryDirectory() as td:
 f=Path(td)/'sample.mov'
 for w,h in [(16,16),(32,24),(64,48),(128,96)]:
  for pattern in ('gradient','bars','testsrc2'):
   raw=bytes((18+x*140//w+y*35//h+c*25 if pattern=='gradient' else [60,130,190,90][x*4//w]+c*12) for y in range(h) for x in range(w) for c in range(3))
   if pattern=='testsrc2':raw=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate=25','-frames:v','1','-pix_fmt','rgb24','-f','rawvideo','-'])
   cmd=[a.ffmpeg,'-v','error','-f','rawvideo','-pix_fmt','rgb24','-s',f'{w}x{h}','-i','-','-frames:v','1','-c:v','rpza','-threads','1','-y',str(f)]
   run(cmd,raw)
   probes=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-of','json',str(f)]));stream=probes['streams'][0];assert stream['codec_name']=='rpza' and stream['pix_fmt']=='rgb555le' and (stream['width'],stream['height'])==(w,h)
   assert len(probes['packets'])==1; q=probes['packets'][0];ref=f.read_bytes()[int(q['pos']):int(q['pos'])+int(q['size'])]
   dec=[a.candidate,'video-decode','rpza','rgb24',str(w),str(h)];enc=[a.candidate,'video-encode','rpza','rgb24',str(w),str(h)]
   reference=run([a.ffmpeg,'-v','error','-i',str(f),'-pix_fmt','rgb24','-f','rawvideo','-'])
   assert run(dec,ref)==reference
   ours=run(enc,raw);g=Path(td)/'native.avi';g.write_bytes(wrap(w,h,ours));ff=run([a.ffmpeg,'-v','error','-xerror','-i',str(g),'-pix_fmt','rgb24','-f','rawvideo','-'])
   assert run(dec,ours)==ff and len(ff)==len(raw)
   peak=max(abs(x-y)for x,y in zip(raw,ff));rms=math.sqrt(sum((x-y)**2 for x,y in zip(raw,ff))/len(raw));assert rms<=4 and peak<=5,(w,h,pattern,peak,rms)
   cases.append(dict(width=w,height=h,pattern=pattern,bytes=len(raw),native_bytes=len(ours),reference_bytes=len(ref),peak=peak,rms=rms,native_sha256=sha(ours),reference_sha256=sha(ref)))
   if w==64 and pattern=='gradient':
    def chunk(body):return bytes([0xe1])+(len(body)+4).to_bytes(3,'big')+body
    for why,b,cmd in [('truncate',ref[:-1],dec),('trailing',ref+b'\0',dec),('skip',chunk(b'\x80\0\0'),dec),('wrong-shape',ref,[a.candidate,'video-decode','rpza','rgb24','32',str(h)]),('short-rgb',raw[:-1],enc),('unscaled',ref,[a.candidate,'video-decode','rpza','rgb24','63',str(h)]),('block-overrun',chunk(b'\xbf\0\0' * 7),dec),('reserved',chunk(b'\xa0\x80\0'),dec)]:
     run(cmd,bytes(b),False);rejected.append(why)
 # Explicit four-color bundle and implicit second-color flag, independent FFmpeg decode.
 for name,w,h,body in [('explicit',8,8,bytes.fromhex('c37c00001f')+bytes.fromhex('1b1b1b1b')*4),('implicit',4,4,bytes.fromhex('7c00801f1b1b1b1b'))]:
  wire=bytes([0xe1])+(len(body)+4).to_bytes(3,'big')+body;g=Path(td)/'manual.avi';g.write_bytes(wrap(w,h,wire))
  ff=run([a.ffmpeg,'-v','error','-xerror','-i',str(g),'-pix_fmt','rgb24','-f','rawvideo','-'])
  assert run([a.candidate,'video-decode','rpza','rgb24',str(w),str(h)],wire)==ff and len(ff)==w*h*3
  cases.append(dict(width=w,height=h,pattern=name,bytes=len(ff),reference_sha256=sha(wire),direction='decode-only'))
print(json.dumps(dict(profile='RPZA RGB555 intra wire; RGB24 reconstruction, one/four/sixteen-color blocks, no skip',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases,rejected=rejected)))
