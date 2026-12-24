"""MS RLE8 complete intra rows, explicit 256-entry BGR0 palette.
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
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',b'\1\0\0\0',0,0,0,0,1,25,0,1,len(packet),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHHIIiiII',40,w,h,1,8,1,w*h,0,0,256,256)+pal
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',packet)))
def unhex(d):return bytes.fromhex(''.join(line.split(': ',1)[1].split('  ',1)[0].replace(' ','') for line in d.strip().splitlines()))
cases=[];rejected=[]
with tempfile.TemporaryDirectory() as td:
 f=Path(td)/'sample.avi'
 for w,h in [(16,16),(31,19),(64,48),(320,128)]:
  for pattern in ('gradient','bars','testsrc2'):
   raw=bytes((18+x*140//w+y*35//h+c*25 if pattern=='gradient' else [60,130,190,90][x*4//w]+c*12) for y in range(h) for x in range(w) for c in range(3))
   if pattern=='testsrc2':raw=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc2=size={w+int(w%2)}x{h+int(h%2)}:rate=25','-vf',f'crop={w}:{h}:0:0:exact=1,format=rgb24','-frames:v','1','-pix_fmt','rgb24','-f','rawvideo','-'])
   run([a.ffmpeg,'-v','error','-f','rawvideo','-pix_fmt','rgb24','-s',f'{w}x{h}','-i','-','-frames:v','1','-c:v','msrle','-pix_fmt','pal8','-threads','1','-y',str(f)],raw)
   probes=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_data','-of','json',str(f)]));stream=probes['streams'][0];assert stream['codec_name']=='msrle' and stream['pix_fmt']=='pal8' and (stream['width'],stream['height'])==(w,h)
   assert stream['extradata_size']==1024;pal=unhex(stream['extradata']);assert len(pal)==1024 and all(pal[i+3]==0 for i in range(0,1024,4))
   assert len(probes['packets'])==1; q=probes['packets'][0];ref=f.read_bytes()[int(q['pos']):int(q['pos'])+int(q['size'])]
   dec=[a.candidate,'msrle-decode40',str(w),str(h)];enc=[a.candidate,'msrle-encode40',str(w),str(h)]
   reference=run([a.ffmpeg,'-v','error','-i',str(f),'-pix_fmt','rgb24','-f','rawvideo','-'])
   assert run(dec,pal+ref)==reference and len(reference)==w*h*3
   ours=run(enc,pal+reference);f.write_bytes(wrap(w,h,pal,ours));ff=run([a.ffmpeg,'-v','error','-xerror','-i',str(f),'-pix_fmt','rgb24','-f','rawvideo','-'])
   assert run(dec,pal+ours)==ff==reference
   cases.append(dict(width=w,height=h,pattern=pattern,bytes=len(reference),native_bytes=len(ours),reference_bytes=len(ref),native_sha256=sha(ours),reference_sha256=sha(ref)))
   if w==64 and pattern=='gradient':
    bad_pal=bytearray(pal);bad_pal[3]=1
    for why,b,cmd in [('truncate',pal+ref[:-1],dec),('trailing',pal+ref+b'\0',dec),('delta',pal+b'\0\2\0\1\0\1',dec),('early-eob',pal+b'\0\1',dec),('bad-palette',bytes(bad_pal)+ref,dec),('run-cross-row',pal+b'\xff\0\0\1',dec),('short-rgb',pal+reference[:-1],enc),('unmapped-rgb',pal+b'\1\2\3'+reference[3:],enc),('bad-pad',pal+b'\0\3\0\1\2\xff\0\1',dec)]:
     run(cmd,bytes(b),False);rejected.append(why)
print(json.dumps(dict(profile='MS RLE8 complete intra rows, BGR0 immutable palette, RGB24 explicit',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases,rejected=rejected)))
