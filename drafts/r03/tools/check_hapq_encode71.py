"""FFmpeg9.1 exact cross-read of native named HapY/HapM/HapA encoder profiles."""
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
def section(wire):
 n=int.from_bytes(wire[:3],'little')
 assert len(wire)>=n+4 and n
 return wire[3],wire[4:n+4],wire[n+4:]
cases=[];reject=0
with tempfile.TemporaryDirectory() as d:
 tmp=Path(d)/'hap.mov'
 for w,h in [(8,8),(13,11),(64,32),(128,96)]:
  run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc=size={w}x{h}','-frames:v','1','-pix_fmt','rgb24','-c:v','rawvideo','-threads','1','-y',str(tmp)])
  base=tmp.read_bytes();blocks=((w+3)//4)*((h+3)//4)
  for profile,pix,tag,nch in [('hap-q','rgb24',b'HapY',3),('hap-q-alpha','rgba',b'HapM',4),('hap-alpha-only','gray',b'HapA',1)]:
   for pattern in ('solid','ramp','blocks','saturated','noise'):
    rng=random.Random(w*h+nch)
    data=[]
    for y in range(h):
     for x in range(w):
      if pattern=='solid':rgb=(128,128,128);al=91
      elif pattern=='ramp':rgb=tuple((a0+x*3+y*2)%256 for a0 in (12,38,64));al=(y*5+x*4)%256
      elif pattern=='blocks':rgb=((x//4*37)%256,(y//4*71)%256,((x+y)//8*37)%256);al=255 if (x+y)%2 else 0
      elif pattern=='saturated':rgb=((255,0,0),(0,255,0),(0,0,255),(255,255,0),(0,255,255),(255,0,255))[(x//4+y//4)%6];al=255 if (x+y)%2 else 0
      else:rgb=tuple(rng.randrange(256) for _ in range(3));al=rng.randrange(256)
      data.extend((al,) if nch==1 else rgb if nch==3 else rgb+(al,))
    raw=bytes(data)
    enc=[a.candidate,'hap-profile-encode71',profile,pix,str(w),str(h)]
    dec=[a.candidate,'video-decode','hap','rgba',str(w),str(h)]
    wire=run(enc,raw);t,body,rest=section(wire);assert not rest
    if nch==4:
     assert t==13
     tc,c,tail=section(body);ta,al,_rest=section(tail)
     assert tc==0xaf and ta==0xa1 and len(c)==blocks*16 and len(al)==blocks*8 and not _rest
    elif nch==3:assert t==0xaf and len(body)==blocks*16
    else:assert t==0xa1 and len(body)==blocks*8
    assert run(enc,raw)==wire
    mov=bytearray(base.replace(b'raw ',tag));at=base.index(b'mdat')+4;j=base.index(b'stsz')+8
    assert int.from_bytes(base[j:j+4],'big')>=len(wire)
    mov[at:at+len(wire)]=wire;mov[j:j+4]=len(wire).to_bytes(4,'big');tmp.write_bytes(mov)
    meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height','-show_data_hash','SHA256','-of','json',str(tmp)]))
    assert meta['streams'][0]['codec_name']=='hap' and meta['packets'][0]['data_hash']=='SHA256:'+sha(wire)
    decoded=run([a.ffmpeg,'-v','error','-xerror','-i',str(tmp),'-frames:v','1','-pix_fmt','rgba','-f','rawvideo','pipe:1'])
    assert len(decoded)==w*h*4 and run(dec,wire)==decoded
    if nch==1:
     assert decoded[0::4]==decoded[1::4]==decoded[2::4]
     color=psnr(raw,decoded[0::4])
     assert color>=dict(solid=100,ramp=35,blocks=100,saturated=100,noise=27)[pattern],(w,h,profile,pattern,color)
    else:
     color=psnr(bytes(v for i,v in enumerate(raw) if nch==3 or i%4!=3),bytes(v for i,v in enumerate(decoded) if i%4!=3))
     assert color>=dict(solid=40,ramp=40,blocks=42,saturated=35,noise=15)[pattern],(w,h,profile,pattern,color)
    alp=psnr(raw[3::4],decoded[3::4]) if nch==4 else psnr(bytes([255])*w*h,decoded[3::4])
    assert alp>=dict(solid=100,ramp=35,blocks=100,saturated=100,noise=27)[pattern],(w,h,profile,pattern,alp)
    for bad in [raw[:-1],raw+b'0']:
     run(enc,bad,True);reject+=1
    cases.append(dict(w=w,h=h,profile=profile,pattern=pattern,color_psnr=color,alpha_psnr=alp,wire=sha(wire),decoded=sha(decoded)))
for profile,pix,w,h in [('hap-q','rgba',8,8),('hap-q-alpha','rgb24',8,8),('hap-alpha-only','rgba',8,8),('hap-q','rgb24',1281,4),('hap-q-alpha','rgba',4,721),('hap-alpha-only','gray',0,4),('unknown','rgb24',8,8)]:
 run([a.candidate,'hap-profile-encode71',profile,pix,str(w),str(h)],bytes(max(0,w*h)),True);reject+=1
print(json.dumps(dict(profile='HapY/HapM scaled YCoCg BC3 and HapA BC4 grayscale explicit named native encoders, uncompressed short sections; FFmpeg9.1 foreign decoder cross-read',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
