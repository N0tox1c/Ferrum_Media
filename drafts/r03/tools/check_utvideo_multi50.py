"""UtVideo YUV420/422/444P8 progressive multislice and RGB/RGBA left prediction.
AVI is only an independent oracle fixture transport; generated technical signals only.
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
def wrap(w,h,bpp,tag,extra,packet):
 def ck(t,b):return t+struct.pack('<I',len(b))+b+(bytes(1) if len(b)%2 else b'')
 def ls(t,b):return ck(b'LIST',t+b)
 avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(packet),w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',tag,0,0,0,0,1,25,0,1,len(packet),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40+len(extra),w,h,1,bpp,tag,w*h*bpp//8,0,0,0,0)+extra
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',packet)))
def unhex(d):return bytes.fromhex(''.join(line.split(': ',1)[1].split('  ',1)[0].replace(' ','') for line in d.strip().splitlines()))
def arg(extra,b):return len(extra).to_bytes(4,'little')+extra+b
cases=[];rejected=[]
with tempfile.TemporaryDirectory() as td:
 f=Path(td)/'sample.avi'
 for mode,pix,wire,tag,format_tag,bpp in [('420','yuv420p','yuv420p',b'ULY0',b'YV12',12),('422','yuv422p','yuv422p',b'ULY2',b'YUY2',16),('444','yuv444p','yuv444p',b'ULY4',b'YV24',24),('rgb','rgb24','gbrp',b'ULRG',bytes([0,0,1,24]),24),('rgba','rgba','gbrap',b'ULRA',bytes([0,0,2,24]),32)]:
  for ns in ([2,3,4] if mode not in ('rgb','rgba') else [1,3,4]):
   header=bytes([0xf0,0,0,1])+format_tag+bytes([4,0,0,0,1,0,0,ns-1])
   for w,h in [(32,18),(64,48),(320,240)]:
    for pattern in ('flat128','noise','stripes'):
     import random
     r=random.Random(1376+w+h);n=w*h*bpp//8
     raw=bytes((128 if pattern=='flat128' else r.randrange(256) if pattern=='noise' else (i//w*61+i%5*11)%256) for i in range(n))
     run([a.ffmpeg,'-v','error','-f','rawvideo','-pix_fmt',pix,'-s',f'{w}x{h}','-i','-','-frames:v','1','-pix_fmt',wire,'-c:v','utvideo','-pred','left','-slices',str(ns),'-threads','1','-y',str(f)],raw)
     probes=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_data','-of','json',str(f)]));stream=probes['streams'][0];assert stream['codec_name']=='utvideo' and stream['pix_fmt']==wire and stream['codec_tag_string']==tag.decode() and (stream['width'],stream['height'])==(w,h)
     if mode not in ('rgb','rgba'):assert stream['color_space']=='bt470bg'
     extra=unhex(stream['extradata']);assert len(extra)==stream['extradata_size']==16 and extra==header
     assert len(probes['packets'])==1;q=probes['packets'][0];ref=f.read_bytes()[int(q['pos']):int(q['pos'])+int(q['size'])]
     dec=[a.candidate,'utvideo-decode50',mode,str(w),str(h)];enc=[a.candidate,'utvideo-encode50',mode,str(w),str(h)]
     reference=run([a.ffmpeg,'-v','error','-i',str(f),'-pix_fmt',pix,'-f','rawvideo','-'])
     assert run(dec,arg(extra,ref))==reference==raw
     ours=run(enc,arg(extra,raw));f.write_bytes(wrap(w,h,bpp,tag,extra,ours));ff=run([a.ffmpeg,'-v','error','-xerror','-i',str(f),'-pix_fmt',pix,'-f','rawvideo','-'])
     assert run(dec,arg(extra,ours))==ff==raw
     cases.append(dict(format=pix,slices=ns,width=w,height=h,pattern=pattern,bytes=len(raw),native_bytes=len(ours),reference_bytes=len(ref),native_sha256=sha(ours),reference_sha256=sha(ref),wire_equal=ours==ref))
     if ns==3 and w==64 and pattern=='stripes':
      bad_count=bytearray(extra);bad_count[15]=8
      bad=bytearray(ref);bad[0]=33
      invalid=bytearray(ref);invalid[:256]=bytes([1])*256
      extent=bytearray(ref);extent[256:260]=bytes([255])*4
      descending=bytearray(ref);descending[260:264]=bytes(4)
      pred=bytearray(ref);pred[-3]=3
      for why,b,cmd in [('truncate',arg(extra,ref[:-8]+ref[-4:]),dec),('trailing-word',arg(extra,ref[:-4]+b'\0'*4+ref[-4:]),dec),('pred',arg(extra,pred),dec),('length',arg(extra,bad),dec),('oversubscribed',arg(extra,invalid),dec),('offset',arg(extra,extent),dec),('descending-offset',arg(extra,descending),dec),('slice-count',arg(bad_count,ref),dec),('truncated-extradata',arg(extra[:-1],ref),dec),('bad-extradata-tail',arg(extra+b'\0',ref),dec),('short-input',arg(extra,raw[:-1]),enc),('odd-width',arg(extra,ref),[a.candidate,'utvideo-decode50',mode,'63',str(h)]),('cross-profile',arg(extra,ref),[a.candidate,'utvideo-decode50','444' if mode!='444' else '420',str(w),str(h)])]:
       run(cmd,bytes(b),False);rejected.append((pix,why))
print(json.dumps(dict(profile='UtVideo progressive multislice YUV420/422/444P8 and single/multislice RGB24/RGBA8, left prediction and frame-local Huffman coding',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases,rejected=rejected)))
