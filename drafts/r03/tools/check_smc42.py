"""SMC complete intra blocks, explicit 256-entry BGR0 palette.
AVI is only the independent oracle fixture transport; no container claim.
"""
import argparse,hashlib,json,subprocess,tempfile,struct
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
def wrap(w,h,pal,packet):
 def ck(t,b):return t+struct.pack('<I',len(b))+b+(bytes(1) if len(b)%2 else b'')
 def ls(t,b):return ck(b'LIST',t+b)
 avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(packet),w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',b'smc ',0,0,0,0,1,25,0,1,len(packet),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,8,b'smc ',w*h,0,0,256,256)+pal
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',packet)))
def unhex(d):return bytes.fromhex(''.join(line.split(': ',1)[1].split('  ',1)[0].replace(' ','') for line in d.strip().splitlines()))
cases=[];rejected=[]
with tempfile.TemporaryDirectory() as td:
 f=Path(td)/'sample.mov'
 for w,h in [(16,16),(32,24),(64,48),(128,96)]:
  for pattern in ('gradient','bars','testsrc2'):
   raw=bytes((18+x*140//w+y*35//h+c*25 if pattern=='gradient' else [60,130,190,90][x*4//w]+c*12) for y in range(h) for x in range(w) for c in range(3))
   if pattern=='testsrc2':raw=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc2=size={w+int(w%2)}x{h+int(h%2)}:rate=25','-vf',f'crop={w}:{h}:0:0:exact=1,format=rgb24','-frames:v','1','-pix_fmt','rgb24','-f','rawvideo','-'])
   run([a.ffmpeg,'-v','error','-f','rawvideo','-pix_fmt','rgb24','-s',f'{w}x{h}','-i','-','-frames:v','1','-c:v','smc','-pix_fmt','pal8','-threads','1','-y',str(f)],raw)
   probes=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_data','-of','json',str(f)]));stream=probes['streams'][0];assert stream['codec_name']=='smc' and stream['pix_fmt']=='pal8' and (stream['width'],stream['height'])==(w,h)
   indexed=run([a.ffmpeg,'-v','error','-i',str(f),'-pix_fmt','pal8','-f','rawvideo','-']);assert len(indexed)==w*h+1024
   pal=bytearray(indexed[-1024:]);assert set(pal[3::4])=={255};pal[3::4]=bytes(256);pal=bytes(pal)
   assert len(probes['packets'])==1; q=probes['packets'][0];ref=f.read_bytes()[int(q['pos']):int(q['pos'])+int(q['size'])]
   dec=[a.candidate,'smc-decode42',str(w),str(h)];enc=[a.candidate,'smc-encode42',str(w),str(h)]
   reference=run([a.ffmpeg,'-v','error','-i',str(f),'-pix_fmt','rgb24','-f','rawvideo','-'])
   assert run(dec,pal+ref)==reference and len(reference)==w*h*3
   ours=run(enc,pal+reference);g=Path(td)/'native.avi';g.write_bytes(wrap(w,h,pal,ours));ff=run([a.ffmpeg,'-v','error','-xerror','-i',str(g),'-pix_fmt','rgb24','-f','rawvideo','-'])
   assert run(dec,pal+ours)==ff==reference
   cases.append(dict(width=w,height=h,pattern=pattern,bytes=len(reference),native_bytes=len(ours),reference_bytes=len(ref),native_sha256=sha(ours),reference_sha256=sha(ref)))
   if w==64 and pattern=='gradient':
    bad_pal=bytearray(pal);bad_pal[3]=1
    def chunk(body):return bytes([0])+(len(body)+4).to_bytes(3,'big')+body
    for why,b,cmd in [('truncate',pal+ref[:-1],dec),('trailing',pal+ref+b'\0',dec),('skip',pal+chunk(b'\x00'),dec),('early',pal+chunk(b'\x60\0'),dec),('bad-palette',bytes(bad_pal)+ref,dec),('block-overrun',pal+chunk(b'\x70\xff\0'),dec),('short-rgb',pal+reference[:-1],enc),('unmapped-rgb',pal+b'\1\2\3'+reference[3:],enc),('uninitialized-book',pal+chunk(b'\x90\0\0\0'),dec),('repeat-orphan',pal+chunk(b'\x20'),dec)]:
     run(cmd,bytes(b),False);rejected.append(why)
 # Real external decoder for repeat previous pair and extended single-color.
 for w,h,name,body in [(16,4,'repeat-pair',bytes.fromhex('6001600240')),(80,4,'extended-solid',bytes.fromhex('701303')),(12,4,'repeat-one',bytes.fromhex('600421'))]:
  wire=bytes([0])+(len(body)+4).to_bytes(3,'big')+body;g=Path(td)/'manual.avi';g.write_bytes(wrap(w,h,pal,wire));ff=run([a.ffmpeg,'-v','error','-xerror','-i',str(g),'-pix_fmt','rgb24','-f','rawvideo','-']);assert run([a.candidate,'smc-decode42',str(w),str(h)],pal+wire)==ff and len(ff)==w*h*3
  cases.append(dict(width=w,height=h,pattern=name,bytes=len(ff),direction='decode-only'))
print(json.dumps(dict(profile='SMC complete intra blocks, BGR0 immutable palette, RGB24 explicit',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases,rejected=rejected)))
