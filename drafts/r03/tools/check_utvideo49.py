"""UtVideo YUV420/422/444P8 progressive single-slice left prediction.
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
 for mode,pix,tag,format_tag,bpp in [('420','yuv420p',b'ULY0',b'YV12',12),('422','yuv422p',b'ULY2',b'YUY2',16),('444','yuv444p',b'ULY4',b'YV24',24)]:
  header=bytes([0xf0,0,0,1])+format_tag+bytes([4,0,0,0,1,0,0,0])
  for w,h in [(32,24),(64,48),(320,240)]:
   for pattern in ('flat128','gradient','noise','testsrc2'):
    import random
    r=random.Random(1376+w+h);n=w*h*bpp//8
    raw=bytes((128 if pattern=='flat128' else 18+i*180//n if pattern=='gradient' else r.randrange(256))for i in range(n))
    if pattern=='testsrc2':raw=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate=25','-frames:v','1','-pix_fmt',pix,'-f','rawvideo','-'])
    run([a.ffmpeg,'-v','error','-f','rawvideo','-pix_fmt',pix,'-s',f'{w}x{h}','-i','-','-frames:v','1','-c:v','utvideo','-pred','left','-slices','1','-threads','1','-y',str(f)],raw)
    probes=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_data','-of','json',str(f)]));stream=probes['streams'][0];assert stream['codec_name']=='utvideo' and stream['pix_fmt']==pix and stream['codec_tag_string']==tag.decode() and stream['color_space']=='bt470bg' and (stream['width'],stream['height'])==(w,h)
    extra=unhex(stream['extradata']);assert len(extra)==stream['extradata_size']==16 and extra==header
    assert len(probes['packets'])==1;q=probes['packets'][0];ref=f.read_bytes()[int(q['pos']):int(q['pos'])+int(q['size'])]
    dec=[a.candidate,'utvideo-decode49',mode,str(w),str(h)];enc=[a.candidate,'utvideo-encode49',mode,str(w),str(h)]
    reference=run([a.ffmpeg,'-v','error','-i',str(f),'-pix_fmt',pix,'-f','rawvideo','-'])
    assert run(dec,arg(extra,ref))==reference==raw
    ours=run(enc,arg(extra,raw));f.write_bytes(wrap(w,h,bpp,tag,extra,ours));ff=run([a.ffmpeg,'-v','error','-xerror','-i',str(f),'-pix_fmt',pix,'-f','rawvideo','-'])
    assert run(dec,arg(extra,ours))==ff==raw
    cases.append(dict(format=pix,width=w,height=h,pattern=pattern,bytes=len(raw),native_bytes=len(ours),reference_bytes=len(ref),native_sha256=sha(ours),reference_sha256=sha(ref),wire_equal=ours==ref))
    if w==64 and pattern=='gradient':
     two_slices=bytearray(extra);two_slices[12]=2
     bad=bytearray(ref);bad[0]=33
     invalid=bytearray(ref);invalid[:256]=bytes([1])*256
     extent=bytearray(ref);extent[256:260]=bytes([255])*4
     pred=bytearray(ref);pred[-3]=3
     for why,b,cmd in [('truncate',arg(extra,ref[:-8]+ref[-4:]),dec),('trailing-word',arg(extra,ref[:-4]+b'\0'*4+ref[-4:]),dec),('pred',arg(extra,pred),dec),('length',arg(extra,bad),dec),('oversubscribed',arg(extra,invalid),dec),('offset',arg(extra,extent),dec),('slice-count',arg(two_slices,ref),dec),('truncated-extradata',arg(extra[:-1],ref),dec),('bad-extradata-tail',arg(extra+b'\0',ref),dec),('short-input',arg(extra,raw[:-1]),enc),('odd-width',arg(extra,ref),[a.candidate,'utvideo-decode49',mode,'63',str(h)]),('cross-profile',arg(extra,ref),[a.candidate,'utvideo-decode49','444' if mode!='444' else '420',str(w),str(h)])]:
      run(cmd,bytes(b),False);rejected.append((pix,why))
print(json.dumps(dict(profile='UtVideo progressive single slice YUV420/422/444P8 left prediction, frame-local Huffman coding',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases,rejected=rejected)))
