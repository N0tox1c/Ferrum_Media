"""Fraps v0/v1 and CYUV independently constructed technical frames and FFmpeg9.1 exact raster comparison."""
import argparse,hashlib,json,random,struct,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
def run(c,b=None,ok=True):
 r=subprocess.run(c,input=b,capture_output=True,timeout=60)
 if ok:assert not r.returncode,(c,r.stderr[:1000])
 else:assert r.returncode and not r.stdout,(c,r.returncode)
 return r.stdout
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
def avi(w,h,fmt,packet):
 tag={'fraps':b'FPS1','cyuv':b'CYUV'}[fmt]
 def ck(t,b):return t+struct.pack('<I',len(b))+b+b'\0'*(len(b)%2)
 def ls(t,b):return ck(b'LIST',t+b)
 avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(packet),w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',tag,0,0,0,0,1,25,0,1,len(packet),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,32,tag,len(packet),0,0,0,0)
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',packet)))
def cmd(action,fmt,w,h,pix='yuv411p'):return [a.candidate,'video-'+action,fmt,pix,str(w),str(h)]
common=[a.ffmpeg,'-nostdin','-v','error','-xerror']


cases=[];reject=[]
for version,sizes in [(0,[(8,2),(16,2),(8,4),(24,6),(320,240),(1920,4)]),(1,[(1,1),(3,7),(8,1),(16,6),(320,240),(1920,4)])]:
 for w,h in sizes:
  for pat in ('gradient','noise','ends'):
   n=w*h;r=random.Random(56000+w+h)
   raw=bytes((i*53+7)%256 if pat=='gradient' else [0,1,254,255][i%4] if pat=='ends' else r.randrange(256) for i in range(n*3//2 if version==0 else n*3))
   if version==0:
    pix='yuv420p';rpix='yuvj420p';parts=[]
    for y in range(h//2):
     for x in range(w//8):
      p=y*w*2+x*8;c=y*(w//2)+x*4
      parts.extend([raw[p:p+8],raw[p+w:p+w+8],raw[n+c:n+c+4],raw[n+n//4+c:n+n//4+c+4]])
    packet=bytes(4)+b''.join(parts)
   else:
    pix=rpix='bgr24';packet=bytes([1,0,0,0])+b''.join(raw[y*w*3:(y+1)*w*3] for y in reversed(range(h)))
   env=avi(w,h,'fraps',packet)
   probes=json.loads(run([a.ffprobe,'-v','error','-show_streams','-of','json','pipe:'],env))['streams'][0]
   assert (probes['codec_name'],probes['pix_fmt'],probes['width'],probes['height'])==('fraps',rpix,w,h)
   if version==0:assert probes['color_range']=='pc' and probes['color_space']=='bt709'
   assert run(common+['-i','pipe:','-frames:v','1','-pix_fmt',rpix,'-f','rawvideo','pipe:'],env)==raw
   assert run(cmd('decode','fraps',w,h,pix),packet)==raw
   cases.append(dict(codec='fraps',version=version,w=w,h=h,pattern=pat,packet_sha=sha(packet),raw_sha=sha(raw)))
   for reason,b in [('truncated',packet[:-1]),('trailing',packet+b'\0'),('wrong version',bytes([version^1])+packet[1:]),('unsupported version',bytes([2])+packet[1:]),('reserved flags',packet[:1]+b'\x80'+packet[2:])]:
    run(cmd('decode','fraps',w,h,pix),b,False);reject.append(['fraps',version,w,h,pat,reason])
for w,h in [(4,1),(8,1),(12,3),(16,8),(320,240),(1920,5)]:
 for pat in ('gradient','noise','wrap'):
  n=w*h;ch=n//4;r=random.Random(56200+w+h)
  if pat=='gradient':packet=bytes((i%256 for i in range(48+n*3//4)))
  elif pat=='noise':packet=bytes(r.randrange(256) for _ in range(48+n*3//4))
  else:packet=bytes([255,254,1,2]*12+[255,255,255]*ch)
  raw=bytearray(n+2*ch)
  for y in range(h):
   yy=u=v=0
   for x in range(w//4):
    j=48+(y*w//4+x)*3;p=y*w+x*4;c=y*w//4+x
    a0,a1,a2=packet[j:j+3]
    if x==0:u=a0&240;v=a1&240;yy=(a0&15)*16
    else:u=(u+packet[16+(a0>>4)])%256;v=(v+packet[32+(a1>>4)])%256;yy=(yy+packet[a0&15])%256
    raw[p]=yy;raw[n+c]=u;raw[n+ch+c]=v
    for k,i in enumerate((a1&15,a2&15,a2>>4),1):yy=(yy+packet[i])%256;raw[p+k]=yy
  env=avi(w,h,'cyuv',packet)
  probes=json.loads(run([a.ffprobe,'-v','error','-show_streams','-of','json','pipe:'],env))['streams'][0]
  assert (probes['codec_name'],probes['pix_fmt'],probes['width'],probes['height'])==('cyuv','yuv411p',w,h)
  assert run(common+['-i','pipe:','-frames:v','1','-pix_fmt','yuv411p','-f','rawvideo','pipe:'],env)==raw
  assert run(cmd('decode','cyuv',w,h,'yuv411p'),packet)==raw
  cases.append(dict(codec='cyuv',w=w,h=h,pattern=pat,packet_sha=sha(packet),raw_sha=sha(raw)))
  for reason,b in [('truncated',packet[:-1]),('trailing',packet+b'\0'),('missing table',packet[1:])]:
   run(cmd('decode','cyuv',w,h,'yuv411p'),b,False);reject.append(['cyuv',w,h,pat,reason])
for fmt,w,h,pix in [('fraps',4,4,'yuv420p'),('fraps',8,3,'yuv420p'),('fraps',4,4,'rgb24'),('cyuv',3,2,'yuv411p'),('cyuv',4,2,'yuv420p'),('cyuv',0,1,'yuv411p'),('cyuv',4097,1,'yuv411p')]:
 run(cmd('decode',fmt,w,h,pix),b'',False);reject.append([fmt,w,h,pix])
for fmt,pix in [('fraps','bgr24'),('cyuv','yuv411p')]:
 run(cmd('encode',fmt,8,2,pix),bytes(48 if fmt=='fraps' else 24),False);reject.append([fmt,'no encoder claim'])
print(json.dumps(dict(profile='Fraps raw v0 YUVJ420 BT709 and v1 bottom-up BGR24 D; CYUV signed/modular deltas YUV411P8 D',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,positive=len(cases),reject_count=len(reject),cases=cases,rejected=reject),indent=2))
