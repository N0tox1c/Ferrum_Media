"""HuffYUV v2 YUV422P8 progressive left predictor with explicit validated length tables.
AVI is only an independent oracle fixture transport; no upstream fixed/proprietary v1 tables.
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
def wrap(w,h,extra,packet):
 def ck(t,b):return t+struct.pack('<I',len(b))+b+(bytes(1) if len(b)%2 else b'')
 def ls(t,b):return ck(b'LIST',t+b)
 avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(packet),w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',b'HFYU',0,0,0,0,1,25,0,1,len(packet),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40+len(extra),w,h,1,16,b'HFYU',w*h*2,0,0,0,0)+extra
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',packet)))
def unhex(d):return bytes.fromhex(''.join(line.split(': ',1)[1].split('  ',1)[0].replace(' ','') for line in d.strip().splitlines()))
def arg(extra,b):return len(extra).to_bytes(4,'little')+extra+b
cases=[];rejected=[]
with tempfile.TemporaryDirectory() as td:
 f=Path(td)/'sample.avi'
 for w,h in [(16,16),(32,24),(64,48),(128,96),(320,240)]:
  for pattern in ('gradient','noise','testsrc2'):
   import random
   r=random.Random(1376+w+h);raw=bytes((18+x*140//w+y*35//h if pattern=='gradient' else r.randrange(256))for y in range(h*2)for x in range(w))
   if pattern=='testsrc2':raw=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate=25','-frames:v','1','-pix_fmt','yuv422p','-f','rawvideo','-'])
   run([a.ffmpeg,'-v','error','-f','rawvideo','-pix_fmt','yuv422p','-s',f'{w}x{h}','-i','-','-frames:v','1','-c:v','huffyuv','-pred','0','-threads','1','-y',str(f)],raw)
   probes=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_data','-of','json',str(f)]));stream=probes['streams'][0];assert stream['codec_name']=='huffyuv' and stream['pix_fmt']=='yuv422p' and (stream['width'],stream['height'])==(w,h)
   extra=unhex(stream['extradata']);assert len(extra)==stream['extradata_size'] and extra[:4]==bytes([0,16,0x20,0])
   assert len(probes['packets'])==1;q=probes['packets'][0];ref=f.read_bytes()[int(q['pos']):int(q['pos'])+int(q['size'])]
   dec=[a.candidate,'huffyuv-decode43',str(w),str(h)];enc=[a.candidate,'huffyuv-encode43',str(w),str(h)]
   reference=run([a.ffmpeg,'-v','error','-i',str(f),'-pix_fmt','yuv422p','-f','rawvideo','-'])
   assert run(dec,arg(extra,ref))==reference==raw
   ours=run(enc,arg(extra,raw));f.write_bytes(wrap(w,h,extra,ours));ff=run([a.ffmpeg,'-v','error','-xerror','-i',str(f),'-pix_fmt','yuv422p','-f','rawvideo','-'])
   assert run(dec,arg(extra,ours))==ff==raw
   cases.append(dict(width=w,height=h,pattern=pattern,bytes=len(raw),native_bytes=len(ours),reference_bytes=len(ref),native_sha256=sha(ours),reference_sha256=sha(ref),table_sha256=sha(extra),wire_equal=ours==ref))
   if w==64 and pattern=='gradient':
    pred=bytearray(extra);pred[0]=1
    bad=bytearray(extra);bad[4]=0
    interlace=bytearray(extra);interlace[2]=0x10
    for why,b,cmd in [('truncate',arg(extra,ref[:-4]),dec),('trailing-word',arg(extra,ref+b'\0'*4),dec),('pred',arg(pred,ref),dec),('malformed-length',arg(bad,ref),dec),('interlaced',arg(interlace,ref),dec),('truncated-extradata',arg(extra[:-1],ref),dec),('bad-extradata-tail',arg(extra+b'\0',ref),dec),('short-input',arg(extra,raw[:-1]),enc),('odd-width',arg(extra,ref),[a.candidate,'huffyuv-decode43','63',str(h)])]:
     run(cmd,bytes(b),False);rejected.append(why)
 # Arbitrary complete table: 256 symbols of length eight, no proprietary defaults.
 w,h=32,17;extra=bytes([0,16,0x20,0])+bytes([8,255,0x28])*3;raw=bytes(i*37%256 for i in range(w*h*2))
 enc=[a.candidate,'huffyuv-encode43',str(w),str(h)];dec=[a.candidate,'huffyuv-decode43',str(w),str(h)]
 ours=run(enc,arg(extra,raw));f.write_bytes(wrap(w,h,extra,ours));ff=run([a.ffmpeg,'-v','error','-xerror','-i',str(f),'-pix_fmt','yuv422p','-f','rawvideo','-'])
 assert run(dec,arg(extra,ours))==ff==raw
 cases.append(dict(width=w,height=h,pattern='caller-supplied-fixed8-table',bytes=len(raw),native_bytes=len(ours),native_sha256=sha(ours),table_sha256=sha(extra),direction='native-encode-cross-read'))
print(json.dumps(dict(profile='HuffYUV v2 8bit YUV422P left progressive explicit complete length tables, no v1/proprietary defaults',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases,rejected=rejected)))
