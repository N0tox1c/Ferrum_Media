"""Signed-source FFmpeg9.1 supplemental oracle for TSCC1 native RGB555LE and fixed palette8 lossless D/E."""
import argparse,hashlib,json,random,struct,subprocess,zlib
from pathlib import Path
p=argparse.ArgumentParser()
for v in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+v,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
def run(cmd,b=b'',reject=False):
 r=subprocess.run(cmd,input=b,capture_output=True,timeout=120)
 assert ((r.returncode!=0 and not r.stdout) if reject else r.returncode==0),(cmd,r.stderr[:450])
 return r.stdout
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
assert a.ffmpeg_sha=='8e4160cf7ccd5492037eb554a9df0b56b12cf0b207c5745c21774a9f3f1015b3'
assert a.ffprobe_sha=='ab4ebec8e706545223dcd99e4e88d0dc434e564fd1165450c6aee80028641d26'
for v,t in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((t+' version 9.1 ').encode())
PAL=bytes(v for i in range(256) for v in (i,i^255,i*3%256,0))
def prefix(bpp):return PAL if bpp==1 else b''
def rgb5(v):return (v<<3)|(v>>2)
def legal(c,bpp):return PAL[4*c[0]:4*c[0]+3] if bpp==1 else bytes(rgb5(v>>3)for v in c)
def avi(w,h,fps,bpp,pkts):
 def ck(t,b):return t+struct.pack('<I',len(b))+b+b'\0'*(len(b)%2)
 def ls(t,b):return ck(b'LIST',t+b)
 tag=b'TSCC';n=len(pkts);mx=max(len(p)for _,p in pkts);avih=struct.pack('<14I',1000000//fps,0,0,0,n,0,1,mx,w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',tag,0,0,0,0,1,fps,0,n,mx,0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,bpp*8,tag,0,0,0,0,0)+prefix(bpp)
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',b''.join(ck(b'00dc',x)for _,x in pkts)))
def pack(pkts):return b''.join(bytes([key])+struct.pack('<I',len(pkt))+pkt for key,pkt in pkts)
def unpack(b):
 out=[]
 while b:
  assert len(b)>=5 and b[0] in (0,1)
  n=struct.unpack_from('<I',b,1)[0];assert 0<n<=len(b)-5
  out.append((b[0],b[5:5+n]));b=b[5+n:]
 return out
def oracle(w,h,fps,bpp,pkts,expected):
 env=avi(w,h,fps,bpp,pkts)
 meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height,pix_fmt,time_base','-show_data_hash','SHA256','-of','json','pipe:'],env))
 st=meta['streams'][0]
 assert (st['codec_name'],st['width'],st['height'],st['pix_fmt'],st['time_base'])==('tscc',w,h,'pal8' if bpp==1 else 'rgb555le',f'1/{fps}')
 assert [x['data_hash']for x in meta['packets']]==['SHA256:'+sha(pkt)for _,pkt in pkts]
 raw=run([a.ffmpeg,'-v','error','-xerror','-i','pipe:','-pix_fmt','bgr24','-f','rawvideo','pipe:'],env)
 assert raw==expected,(w,h,fps,bpp,len(pkts),len(raw),len(expected))
 return raw
def comp(b,mode):
 if mode=='stored':return zlib.compress(b,0)
 if mode=='fixed':
  c=zlib.compressobj(6,zlib.DEFLATED,15,8,zlib.Z_FIXED);return c.compress(b)+c.flush()
 return zlib.compress(b,9)
def foreign(w,h,n,bpp,seed,pattern):
 r=random.Random(seed);img=bytearray(w*h*3);pkts=[];expected=bytearray()
 color=lambda:legal(bytes(r.randrange(256)for _ in range(3)),bpp)
 def pixel(c):return bytes([c[0]]) if bpp==1 else struct.pack('<H',sum((v>>3)<<(5*i)for i,v in enumerate(c))|(r.randrange(2)<<15))
 def setrow(y,x,pixels):
  at=3*((h-1-y)*w+x);v=b''.join(pixels);img[at:at+len(v)]=v
 for i in range(n):
  key=i==0 or i==3;body=bytearray();y=0
  if not key and i%2 and h>1:
   dy=min(h-1,r.randrange(1,256));body.extend([0,2,0,dy]);y+=dy
  while y<h:
   x=0
   if not key and i%2 and y==h-1:break # early EOP
   while x<w:
    k=min(w-x,r.randrange(1,256))
    typ=r.randrange(3)
    if not key and typ==0:
     if x+k==w:break
     body.extend([0,2,k,0]);x+=k
    elif typ==1 or k<3 or pattern=='stored' and i%2==0:
     c=color();body.append(k);body.extend(pixel(c));setrow(y,x,[c]*k);x+=k
    else:
     pixels=[color()for _ in range(k)];body.extend([0,k]);body.extend(b''.join(pixel(c)for c in pixels));
     if bpp==1 and k%2:body.append(r.randrange(256))
     setrow(y,x,pixels);x+=k
   if key and y==h-1 and i%2==0:break # full last row, direct EOP
   body.extend([0,0]);y+=1
  body.extend([0,1]);pkts.append((int(key),comp(body,pattern)));expected.extend(img)
 return pkts,bytes(expected)
def raw_sequence(w,h,n,seed,mode,bpp):
 if mode=='static':return legal(bytes([7,19,131]),bpp)*(w*h*n)
 r=random.Random(seed);size=w*h*3;out=bytearray()
 if mode=='noise':
  frame=bytearray(r.randrange(256)for _ in range(size))
 else:
  frame=bytearray(bytes([7,19,131])*(w*h))
 for i in range(n):
  if mode=='static':pass
  elif mode=='moving':
   # Moving rectangle with unchanged prefix/suffix on every row.
   frame=bytearray(bytes([7,19,131])*(w*h));x=i%w;y=i%h
   for yy in range(y,min(y+max(1,h//4),h)):
    at=3*(yy*w+x);k=min(max(1,w//4),w-x);frame[at:at+3*k]=bytes([i*13%256,51,190])*k
  elif mode=='noise':
   if i%2:
    x=r.randrange(w);y=r.randrange(h);at=3*(y*w+x);k=w-x
    frame[at:at+3*k]=bytes(r.randrange(256)for _ in range(3*k))
  elif mode=='ramp':
   frame=bytearray(bytes(((col*13+row*17+plane*31+i*3)%256)for row in range(h)for col in range(w)for plane in range(3)))
  out.extend(frame)
 return b''.join(legal(out[i:i+3],bpp)for i in range(0,len(out),3))
def skips(plain,bpp):
 pos=0;skips=0
 while pos<len(plain):
  n=plain[pos];pos+=1
  if n:pos+=bpp;continue
  v=plain[pos];pos+=1
  if v==0:continue
  if v==1:assert pos==len(plain);return skips
  if v==2:pos+=2;skips+=1
  else:pos+=v*bpp+(v%2 if bpp==1 else 0)
 raise AssertionError('missing EOP')
cases=[];reject=0
for bpp,profile in [(1,'palette8-temporal'),(2,'rgb555-temporal')]:
 for w,h in [(7,5),(17,13),(64,48),(320,200),(640,480)]:
  fps=15 if bpp==1 else 30;n=5
  d=[a.candidate,'tscc-decode87',profile,str(w),str(h),str(fps),str(n)]
  for mode in ('stored','fixed','dynamic'):
   pkts,expected=foreign(w,h,n,bpp,w*h+bpp,mode);wire=pack(pkts)
   raw=oracle(w,h,fps,bpp,pkts,expected);assert run(d,prefix(bpp)+wire)==raw
   def p0(x):return pack([(1,x)]+pkts[1:])
   def p1(x):return pack([pkts[0],(0,x)]+pkts[2:])
   wrong=bytearray(pkts[0][1]);wrong[-1]^=1
   cap=(bpp+3)*w*h+2*h+2
   for invalid in [wire[:-1],wire+b'x',b'\x02'+wire[1:],p0(bytes(wrong)),p0(pkts[0][1]+b'x'),p0(pkts[0][1]+pkts[0][1]),p0(zlib.compress(bytes(cap+1))),p0(zlib.compress(b'\0\1')),p0(zlib.compress(b'\0\2\1\0\0\1')),p1(zlib.compress(b'\0\2\0\0\0\1')),p1(zlib.compress(b'\0\2\0\xff'*(h//255+1)+b'\0\1')),p1(zlib.compress(b'\0\3'+bytes(3*bpp-1))),p1(zlib.compress(b'\0\1x'))]:
    run(d,prefix(bpp)+invalid,True);reject+=1
   cases.append(dict(direction='D',w=w,h=h,n=n,fps=fps,bpp=bpp,mode=mode,packet=sha(wire),raw=sha(raw)))
  n=10 if w*h<100000 else 5
  d=[a.candidate,'tscc-decode87',profile,str(w),str(h),str(fps),str(n)]
  e=[a.candidate,'tscc-encode87',profile,str(w),str(h),str(fps),str(n)]
  for mode in ('static','moving','noise','ramp'):
   raw=raw_sequence(w,h,n,w*h,mode,bpp);wire=run(e,prefix(bpp)+raw);pkts=unpack(wire)
   assert [k for k,_ in pkts]==[int(i%8==0)for i in range(n)]
   assert oracle(w,h,fps,bpp,pkts,raw)==raw and run(d,prefix(bpp)+wire)==raw
   assert run(e,prefix(bpp)+raw)==wire
   if mode=='static':assert all(zlib.decompress(pkt)==b'\0\1' for key,pkt in pkts if not key) and len(pkts[1][1])<len(pkts[0][1])
   if mode=='moving':assert any(skips(zlib.decompress(pkt),bpp)>0 for key,pkt in pkts if not key)
   run(e,prefix(bpp)+raw[:-1],True);reject+=1
   cases.append(dict(direction='E-crossread',w=w,h=h,n=n,fps=fps,bpp=bpp,mode=mode,packet=sha(wire),raw=sha(raw),first_packet=len(pkts[0][1]),second_packet=len(pkts[1][1])))
# Maximum raster, key plus static delta, both wire sizes and rates.
for bpp,profile in [(1,'palette8-temporal'),(2,'rgb555-temporal')]:
 w,h,n,fps=1920,1080,2,60;raw=raw_sequence(w,h,n,3,'static',bpp)
 e=[a.candidate,'tscc-encode87',profile,str(w),str(h),str(fps),str(n)]
 d=[a.candidate,'tscc-decode87',profile,str(w),str(h),str(fps),str(n)]
 wire=run(e,prefix(bpp)+raw);pkts=unpack(wire);assert oracle(w,h,fps,bpp,pkts,raw)==raw and run(d,prefix(bpp)+wire)==raw
 run(d,prefix(bpp)+wire[:-1],True);reject+=1
 cases.append(dict(direction='E-crossread',w=w,h=h,n=n,fps=fps,bpp=bpp,mode='static',packet=sha(wire),raw=sha(raw)))
for profile,w,h,fps,n in [('bad-profile',7,5,25,2),('rgb555-temporal',0,1,25,2),('rgb555-temporal',1921,1080,25,2),('rgb555-temporal',1920,1081,25,2),('rgb555-temporal',7,5,0,2),('rgb555-temporal',7,5,61,2),('rgb555-temporal',7,5,25,0),('rgb555-temporal',7,5,25,33)]:
 for action in ('tscc-decode87','tscc-encode87'):
  run([a.candidate,action,profile,str(w),str(h),str(fps),str(n)],b'',True);reject+=1
# Exhaustive representable code-space; RGB555 high bit is irrelevant.
for bpp,profile,w,h in [(1,'palette8-temporal',256,1),(2,'rgb555-temporal',256,128)]:
 rows=[];expected=[]
 for y in range(h):
  values=range(y*w,(y+1)*w)
  pixels=[bytes([v]) if bpp==1 else struct.pack('<H',v|((v%2)<<15))for v in values]
  colors=[PAL[4*v:4*v+3] if bpp==1 else bytes(rgb5((v>>(5*i))&31)for i in range(3))for v in values]
  rows.append(bytes([0,255])+b''.join(pixels[:255])+(b'\x4e' if bpp==1 else b'')+bytes([1])+pixels[255]+bytes([0,0]))
  expected.append(b''.join(colors))
 pkts=[(1,zlib.compress(b''.join(rows)+bytes([0,1])))]
 raw=b''.join(reversed(expected));wire=pack(pkts)
 d=[a.candidate,'tscc-decode87',profile,str(w),str(h),'25','1']
 e=[a.candidate,'tscc-encode87',profile,str(w),str(h),'25','1']
 assert oracle(w,h,25,bpp,pkts,raw)==raw and run(d,prefix(bpp)+wire)==raw
 encoded=run(e,prefix(bpp)+raw);assert oracle(w,h,25,bpp,unpack(encoded),raw)==raw and run(d,prefix(bpp)+encoded)==raw
 cases.append(dict(direction='D/E-exhaustive',w=w,h=h,n=1,fps=25,bpp=bpp,mode='all-codes',packet=sha(wire),encoded=sha(encoded),raw=sha(raw)))
# Rejection cases independent of compressed member bytes.
for bpp,profile in [(1,'palette8-temporal'),(2,'rgb555-temporal')]:
 w,h,n,fps=7,5,2,25
 raw=raw_sequence(w,h,n,7,'noise',bpp)
 e=[a.candidate,'tscc-encode87',profile,str(w),str(h),str(fps),str(n)]
 d=[a.candidate,'tscc-decode87',profile,str(w),str(h),str(fps),str(n)]
 wire=run(e,prefix(bpp)+raw)
 bad=bytearray(raw);bad[0:3]=bytes([1,1,1]);run(e,prefix(bpp)+bad,True);reject+=1
 if bpp==1:
  for action,data in [(e,raw),(d,wire)]:
   run(action,PAL[:-1]+data,True);reject+=1
   bad=bytearray(PAL);bad[3]=1;run(action,bad+data,True);reject+=1
  # Odd absolute count followed by missing pad must not silently end.
  run(d,PAL+pack([(1,zlib.compress(bytes([0,3,1,2,3]))),(0,zlib.compress(bytes([0,1])))]),True);reject+=1
print(json.dumps(dict(profile='TSCC1 native RGB555LE/fixed BGR0 palette8 temporal D/E, exact representable-color BGR24, 1..1920×1..1080 at 1..60fps',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
