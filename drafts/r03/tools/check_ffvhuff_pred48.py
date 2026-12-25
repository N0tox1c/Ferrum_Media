"""FFVHuff planar YUV444P8 and YUV420/422P10LE progressive gradient predictor with explicit validated length tables.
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
def wrap(w,h,bpp,extra,packet):
 def ck(t,b):return t+struct.pack('<I',len(b))+b+(bytes(1) if len(b)%2 else b'')
 def ls(t,b):return ck(b'LIST',t+b)
 avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(packet),w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',b'FFVH',0,0,0,0,1,25,0,1,len(packet),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40+len(extra),w,h,1,24,b'FFVH',w*h*3,0,0,0,0)+extra
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',packet)))
def unhex(d):return bytes.fromhex(''.join(line.split(': ',1)[1].split('  ',1)[0].replace(' ','') for line in d.strip().splitlines()))
def arg(extra,b):return len(extra).to_bytes(4,'little')+extra+b
cases=[];rejected=[]
with tempfile.TemporaryDirectory() as td:
 f=Path(td)/'sample.avi'
 for mode,pix,header,bpp in [('420','yuv420p10le',bytes([0,0x95,0x21,1]),24),('422','yuv422p10le',bytes([0,0x91,0x21,1]),32),('444','yuv444p',bytes([0,0x70,0x21,1]),24)]:
  width,bits=(1,8) if mode=='444' else (2,10)
  for predictor in (1,):
   header=bytes([predictor])+header[1:]
   for w,h in [(32,24),(64,48),(320,240)]:
    for pattern in ('gradient','noise','testsrc2'):
     import random
     r=random.Random(1376+w+h);n=w*h*bpp//(8*width);raw=b''.join((18*width*width+i*180*width*width//n if pattern=='gradient' else r.randrange(1<<bits)).to_bytes(width,'little')for i in range(n))
     if pattern=='testsrc2':raw=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate=25','-frames:v','1','-pix_fmt',pix,'-f','rawvideo','-'])
     run([a.ffmpeg,'-v','error','-f','rawvideo','-pix_fmt',pix,'-s',f'{w}x{h}','-i','-','-frames:v','1','-c:v','ffvhuff','-pred',str(predictor),'-threads','1','-y',str(f)],raw)
     probes=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_data','-of','json',str(f)]));stream=probes['streams'][0];assert stream['codec_name']=='ffvhuff' and stream['pix_fmt']==pix and (stream['width'],stream['height'])==(w,h)
     extra=unhex(stream['extradata']);assert len(extra)==stream['extradata_size'] and extra[:4]==header
     assert len(probes['packets'])==1;q=probes['packets'][0];ref=f.read_bytes()[int(q['pos']):int(q['pos'])+int(q['size'])]
     dec=[a.candidate,'ffvhuff-decode48',mode,str(w),str(h)];enc=[a.candidate,'ffvhuff-encode48',mode,str(w),str(h)]
     reference=run([a.ffmpeg,'-v','error','-i',str(f),'-pix_fmt',pix,'-f','rawvideo','-'])
     assert run(dec,arg(extra,ref))==reference==raw
     ours=run(enc,arg(extra,raw));f.write_bytes(wrap(w,h,bpp,extra,ours));ff=run([a.ffmpeg,'-v','error','-xerror','-i',str(f),'-pix_fmt',pix,'-f','rawvideo','-'])
     assert run(dec,arg(extra,ours))==ff==raw
     cases.append(dict(format=pix,width=w,height=h,pattern=pattern,predictor=predictor,bytes=len(raw),native_bytes=len(ours),reference_bytes=len(ref),native_sha256=sha(ours),reference_sha256=sha(ref),table_sha256=sha(extra),wire_equal=ours==ref))
     if w==64 and pattern=='gradient':
      pred=bytearray(extra);pred[0]=2
      bad=bytearray(extra);bad[4]=0
      interlace=bytearray(extra);interlace[2]=0x10
      for why,b,cmd in [('truncate',arg(extra,ref[:-4]),dec),('trailing-word',arg(extra,ref+b'\0'*4),dec),('pred',arg(pred,ref),dec),('malformed-length',arg(bad,ref),dec),('interlaced',arg(interlace,ref),dec),('truncated-extradata',arg(extra[:-1],ref),dec),('bad-extradata-tail',arg(extra+b'\0',ref),dec),('short-input',arg(extra,raw[:-1]),enc),('odd-width',arg(extra,ref),[a.candidate,'ffvhuff-decode48',mode,'63',str(h)]),('cross-profile',arg(extra,ref),[a.candidate,'ffvhuff-decode48','422' if mode=='420' else '420',str(w),str(h)])]:
       run(cmd,bytes(b),False);rejected.append((pix,predictor,why))
      if width==2:run(enc,arg(extra,b"\0\x04"+raw[2:]),False);rejected.append((pix,predictor,"input-high-bits"))
   w,h=32,18;extra=header+((bytes([10,255])*4+bytes([0x8a])) if width==2 else bytes([8,255,0x28]))*3;raw=b''.join((i*37%(1<<bits)).to_bytes(width,'little')for i in range(w*h*bpp//(8*width)))
   enc=[a.candidate,'ffvhuff-encode48',mode,str(w),str(h)];dec=[a.candidate,'ffvhuff-decode48',mode,str(w),str(h)]
   ours=run(enc,arg(extra,raw));f.write_bytes(wrap(w,h,bpp,extra,ours));ff=run([a.ffmpeg,'-v','error','-xerror','-i',str(f),'-pix_fmt',pix,'-f','rawvideo','-'])
   assert run(dec,arg(extra,ours))==ff==raw
   cases.append(dict(format=pix,width=w,height=h,pattern='caller-supplied-complete-table',predictor=predictor,bytes=len(raw),native_bytes=len(ours),native_sha256=sha(ours),table_sha256=sha(extra),direction='native-encode-cross-read'))
print(json.dumps(dict(profile='FFVHuff progressive planar gradient 8-bit YUV444 and 10-bit YUV420/422 caller-supplied complete length tables',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases,rejected=rejected)))
