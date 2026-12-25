"""DV25 error-marker payload vs pinned independent FFmpeg 9.1."""
import argparse,hashlib,json,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(cmd,input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
cases=[];reject=[]
with tempfile.TemporaryDirectory() as td:
 path=Path(td)/'sample.dv'
 for h,fps,pix in ((576,'25','yuv420p'),(480,'30000/1001','yuv411p')):
  for src in ('testsrc2','smptebars'):
   b=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'{src}=size=720x{h}:rate={fps}','-frames:v','1','-pix_fmt',pix,'-c:v','dvvideo','-threads','1','-f','dv','pipe:1'])
   assert len(b)==(144000 if h==576 else 120000)
   path.write_bytes(b);info=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height,pix_fmt','-show_data_hash','SHA256','-of','json',str(path)]))
   st=info['streams'][0];assert (st['codec_name'],st['width'],st['height'],st['pix_fmt'])==('dvvideo',720,h,pix)
   assert info['packets'][0]['data_hash']=='SHA256:'+sha(b)
   for pattern in ('clean','sparse','dense'):
    data=bytearray(b);vid=0
    for pos in range(0,len(data),80):
     if data[pos]>>5==4:
      sta=(vid%16) if pattern=='dense' or (pattern=='sparse' and vid%23==0) else 0
      data[pos+3]=(data[pos+3]&15)|(sta<<4);vid+=1
    data=bytes(data);path.write_bytes(data)
    for mask in (0,0xfffe,1,0xffff,0x8421,0x40,0x8000,0x0202):
     opts='dv_error_marker=sta='+str(mask)
     ref=run([a.ffmpeg,'-v','error','-f','dv','-i',str(path),'-map','0:v','-c','copy','-bsf:v',opts,'-f','data','pipe:1'])
     assert len(ref)==len(data)
     for pos in range(0,len(data),80):
      x=data[pos:pos+80];y=ref[pos:pos+80];assert x[:4]==y[:4]
      if x[0]>>5!=4 or not mask>>(x[3]>>4)&1:assert x==y
     got=run([a.candidate,'dv-marker68',str(mask)],data);assert got==ref,(h,src,pattern,mask)
     cases.append([h,src,pattern,mask,sha(got)])
  for label,mal in [('empty',b''),('truncate',b[:-1]),('tail',b+b'\0'),('wrong-dsf',b[:3]+bytes([b[3]^128])+b[4:]),('type',b[:80]+b'\x1f'+b[81:]),('sequence',b[:12001]+bytes([b[12001]^16])+b[12002:]),('video-index',b[:562]+b'\xff'+b[563:]),('audio-index',b[:482]+b'\xff'+b[483:]),('channel',b[:561]+b'\x06'+b[562:]),('second-frame',b+b)]:
   r=subprocess.run([a.candidate,'dv-marker68','65534'],input=mal,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append([h,label])
print(json.dumps(dict(profile='DV25 SD DIF ID aligned 525/60 and 625/50, yellow DC-only marker with configurable 16-bit STA mask, preserves other DIF data and packet metadata; no DV50/100 or custom colors',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
