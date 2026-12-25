"""Hap1/Hap5 uncompressed BC1/3 encoder: exact foreign cross-read, measured RGB/alpha quality."""
import argparse,hashlib,json,math,random,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for v in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+v,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
def run(cmd,b=b'',reject=False):
 r=subprocess.run(cmd,input=b,capture_output=True,timeout=90)
 assert ((r.returncode!=0 and not r.stdout) if reject else r.returncode==0),(cmd,r.stderr[:450])
 return r.stdout
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
for v,t in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((t+' version 9.1 ').encode())
def psnr(a,b):
 assert len(a)==len(b)
 mse=sum((x-y)**2 for x,y in zip(a,b))/len(a)
 return 10*math.log10(255**2/mse) if mse else 100.0
cases=[];reject=0
with tempfile.TemporaryDirectory() as d:
 tmp=Path(d)/'hap.mov'
 for w,h in [(4,4),(13,11),(64,32),(128,96)]:
  run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc=size={w}x{h}','-frames:v','1','-pix_fmt','rgb24','-c:v','rawvideo','-threads','1','-y',str(tmp)])
  base=tmp.read_bytes()
  for pix,tag,block,typ,nch in [('rgb24',b'Hap1',8,0xab,3),('rgba',b'Hap5',16,0xae,4)]:
   for pattern in ('solid','ramp','blocks','noise'):
    rng=random.Random(w*h+nch)
    data=[]
    for y in range(h):
     for x in range(w):
      if pattern=='solid':rgb=(255,0,0);al=255
      elif pattern=='ramp':rgb=tuple((a0+x*3+y*2)%256 for a0 in (12,38,64));al=(y*5+x*4)%256
      elif pattern=='blocks':rgb=((x//4*37)%256,(y//4*71)%256,((x+y)//8*37)%256);al=255 if (x+y)%2 else 0
      else:rgb=tuple(rng.randrange(256) for _ in range(3));al=rng.randrange(256)
      data.extend(rgb if nch==3 else rgb+(al,))
    raw=bytes(data)
    enc=[a.candidate,'video-encode','hap',pix,str(w),str(h)]
    dec=[a.candidate,'video-decode','hap','rgba',str(w),str(h)]
    wire=run(enc,raw);expected=((w+3)//4)*((h+3)//4)*block
    assert len(wire)==4+expected and wire[3]==typ and int.from_bytes(wire[:3],'little')==expected
    assert run(enc,raw)==wire
    mov=bytearray(base.replace(b'raw ',tag));at=base.index(b'mdat')+4;j=base.index(b'stsz')+8
    assert int.from_bytes(base[j:j+4],'big')>=len(wire)
    mov[at:at+len(wire)]=wire;mov[j:j+4]=len(wire).to_bytes(4,'big');tmp.write_bytes(mov)
    meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height','-show_data_hash','SHA256','-of','json',str(tmp)]))
    assert meta['streams'][0]['codec_name']=='hap' and meta['packets'][0]['data_hash']=='SHA256:'+sha(wire)
    decoded=run([a.ffmpeg,'-v','error','-xerror','-i',str(tmp),'-frames:v','1','-pix_fmt','rgba','-f','rawvideo','pipe:1'])
    assert len(decoded)==w*h*4 and run(dec,wire)==decoded
    rgb=psnr(bytes(v for i,v in enumerate(raw) if nch==3 or i%4!=3),bytes(v for i,v in enumerate(decoded) if i%4!=3))
    assert rgb>=dict(solid=100,ramp=38,blocks=40,noise=13)[pattern],(w,h,pix,pattern,rgb)
    alpha=psnr(raw[3::4],decoded[3::4]) if nch==4 else psnr(bytes([255])*w*h,decoded[3::4])
    assert alpha>=dict(solid=100,ramp=35,blocks=100,noise=27)[pattern],(w,h,pix,pattern,alpha)
    for bad in [raw[:-1],raw+b'0']:
     run(enc,bad,True);reject+=1
    cases.append(dict(w=w,h=h,pix=pix,pattern=pattern,rgb_psnr=rgb,alpha_psnr=alpha,wire=sha(wire),decoded=sha(decoded)))
for pix,w,h in [('gray',4,4),('rgba',1281,4),('rgb24',4,721),('rgba',0,4)]:
 run([a.candidate,'video-encode','hap',pix,str(w),str(h)],b'',True);reject+=1
print(json.dumps(dict(profile='Hap1 RGB24 / Hap5 RGBA8 encoder raw short section; 1..1280x720, partial edge replication; FFmpeg9.1 cross-read only',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
