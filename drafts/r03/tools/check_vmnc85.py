"""FFmpeg9.1 oracle for native VMware screen VMnc: raw/Hextile sequential updates."""
import argparse,hashlib,json,random,struct,subprocess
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
def avi(w,h,fps,pkts):
 def ck(t,b):return t+struct.pack('<I',len(b))+b+b'\0'*(len(b)%2)
 def ls(t,b):return ck(b'LIST',t+b)
 tag=b'VMnc';n=len(pkts);mx=max(map(len,pkts));avih=struct.pack('<14I',1000000//fps,0,0,0,n,0,1,mx,w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',tag,0,0,0,0,1,fps,0,n,mx,0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,32,tag,0,0,0,0,0)
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',b''.join(ck(b'00dc',x)for x in pkts)))
def record(x,y,w,h,t,b):return struct.pack('>HHHHI',x,y,w,h,t)+b
def fmt(be):return struct.pack('>BBBBHHHBBB3x',32,24,int(be),1,255,255,255,16,8,0)
def desc(w,h,be):return record(0,0,w,h,int.from_bytes(b'WMVi','big'),fmt(be))
def pkt(rs):return b'\0\0'+struct.pack('>H',len(rs))+b''.join(rs)
def pack(pkts):return b''.join(struct.pack('<I',len(x))+x for x in pkts)
def wire(c,be,pad=0):
 r,g,b=c
 return bytes([pad,r,g,b]) if be else bytes([b,g,r,pad])
def oracle(w,h,fps,pkts,expected):
 env=avi(w,h,fps,pkts)
 meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height,pix_fmt,time_base','-show_data_hash','SHA256','-of','json','pipe:'],env))
 st=meta['streams'][0]
 assert (st['codec_name'],st['width'],st['height'],st['pix_fmt'],st['time_base'])==('vmnc',w,h,'bgr0',f'1/{fps}')
 assert [x['data_hash']for x in meta['packets']]==['SHA256:'+sha(x)for x in pkts]
 raw=run([a.ffmpeg,'-v','error','-xerror','-i','pipe:','-pix_fmt','rgb24','-f','rawvideo','pipe:'],env)
 assert raw==expected,(w,h,fps,len(pkts),len(raw),len(expected))
 return raw
def sample(w,h,n,seed,be,mode):
 r=random.Random(seed);img=bytearray(w*h*3);pkts=[];expected=bytearray()
 color=lambda:bytes(r.randrange(256)for _ in range(3))
 def fill(x,y,ww,hh,c):
  for row in range(y,y+hh):img[3*(row*w+x):3*(row*w+x+ww)]=c*ww
 def raw(x,y,ww,hh,be):
  b=bytearray()
  for row in range(y,y+hh):
   # Ramp and random X padding exercises true 24-bit projection.
   z=[]
   for col in range(x,x+ww):
    c=bytes([(col*7+row*13)%256,(row*17+col)%256,(row+col*11)%256]);z.append(c);b.extend(wire(c,be,r.randrange(256)))
   img[3*(row*w+x):3*(row*w+x+ww)]=b''.join(z)
  return bytes(b)
 def hextile(x,y,ww,hh,be,mode):
  bg=fg=None;body=bytearray();j=0
  for ty in range(0,hh,16):
   for tx in range(0,ww,16):
    tw=min(16,ww-tx);th=min(16,hh-ty);xx=x+tx;yy=y+ty
    t=j%7;j+=1
    if mode=='mixed' and t==0:
     body.append(1);body.extend(raw(xx,yy,tw,th,be));bg=fg=None;continue
    flags=0;colors=bytearray();subs=bytearray()
    if bg is None or t==1 or mode=='solid' and t%3==0:
     bg=color();flags|=2;colors.extend(wire(bg,be,r.randrange(256)))
    fill(xx,yy,tw,th,bg)
    if mode!='solid' and t in (2,3,4,5):
     flags|=8;colored=t==4
     if colored:flags|=16
     elif fg is None or t==2:
      fg=color();flags|=4;colors.extend(wire(fg,be,r.randrange(256)))
     subs.append(2)
     for _ in range(2):
      sx=r.randrange(tw);sy=r.randrange(th);sw=r.randrange(1,tw-sx+1);sh=r.randrange(1,th-sy+1)
      c=color() if colored else fg
      if colored:subs.extend(wire(c,be,r.randrange(256)))
      subs.extend([(sx<<4)|sy,((sw-1)<<4)|(sh-1)])
      fill(xx+sx,yy+sy,sw,sh,c)
     if colored:fg=None
    body.extend([flags]);body.extend(colors);body.extend(subs)
  return bytes(body)
 for i in range(n):
  key=i==0 or i==3
  if key:
   if i:be=not be
   rects=[desc(w,h,be)]
   # Cover full key with independently encoded disjoint rectangles.
   split=w//2 if w>1 else w
   ro=[(0,0,split,h)]+([(split,0,w-split,h)] if split<w else [])
  else:
   rects=[]
   ro=[]
   for j in range(1+i%3):
    x=r.randrange(w);y=r.randrange(h);ww=r.randrange(1,w-x+1);hh=r.randrange(1,h-y+1);ro.append((x,y,ww,hh))
  for j,(x,y,ww,hh) in enumerate(ro):
   if mode=='raw' or mode=='mixed' and j%2==1:
    rects.append(record(x,y,ww,hh,0,raw(x,y,ww,hh,be)))
   else:
    rects.append(record(x,y,ww,hh,5,hextile(x,y,ww,hh,be,mode)))
  pkts.append(pkt(rects));expected.extend(img)
 return pkts,bytes(expected)
cases=[];reject=0
for w,h in [(7,5),(17,13),(33,35),(64,48),(320,200),(640,480)]:
 for be in (False,True):
  for mode in ('raw','solid','hextile','mixed'):
   n=7 if (w*h)<50000 else 4;fps=15 if be else 30
   pkts,expected=sample(w,h,n,w*h+int(be),be,mode);wire_data=pack(pkts)
   raw=oracle(w,h,fps,pkts,expected)
   cmd=[a.candidate,'vmnc-decode85',str(w),str(h),str(fps),str(n)]
   assert run(cmd,wire_data)==raw
   def p0(x):return pack([x]+pkts[1:])
   def p1(x):return pack([pkts[0],x]+pkts[2:])
   wrong=bytearray(pkts[0]);wrong[16]=16
   for invalid in [wire_data[:-1],wire_data+b'0',p0(bytes(wrong)),p0(pkt([desc(w,h,be)])),p0(pkt([record(0,0,1,1,0,wire(bytes([1,2,3]),be))])),p1(pkt([record(w,0,1,1,0,bytes(4))])),p1(pkt([record(0,0,1,1,5,b'\0')])),p1(pkt([record(0,0,1,1,5,b'\x20')])),p1(pkt([record(0,0,1,1,5,b'\x1a'+bytes(4)+b'\1'+bytes(4)+b'\x11\0')])),p1(pkt([record(0,0,1,1,5,b'\x06'+bytes(8)+b'X')])),p1(pkt([record(0,0,1,1,1,bytes(4))])),p1(pkt([record(0,0,1,1,0,bytes(3))]))]:
    run(cmd,invalid,True);reject+=1
   cases.append(dict(w=w,h=h,n=n,fps=fps,endian='be'if be else 'le',pattern=mode,packet=sha(wire_data),raw=sha(raw)))
# Full HD compressed screen updates at supported maximum raster.
for be in (False,True):
 w,h,n,fps=1920,1080,2,60;pkts,expected=sample(w,h,n,82,be,'solid')
 raw=oracle(w,h,fps,pkts,expected);wire_data=pack(pkts);cmd=[a.candidate,'vmnc-decode85',str(w),str(h),str(fps),str(n)]
 assert run(cmd,wire_data)==raw
 run(cmd,wire_data[:-1],True);reject+=1
 cases.append(dict(w=w,h=h,n=n,fps=fps,endian='be'if be else 'le',pattern='solid',packet=sha(wire_data),raw=sha(raw)))
for w,h,fps,n in [(0,1,25,2),(1921,1080,25,2),(1920,1081,25,2),(7,5,0,2),(7,5,61,2),(7,5,25,0),(7,5,25,33)]:
 run([a.candidate,'vmnc-decode85',str(w),str(h),str(fps),str(n)],b'',True);reject+=1
print(json.dumps(dict(profile='VMware VMnc screen video sequential RGB24, 32-bit RGB888 RFB LE/BE, WMVi full-coverage key, raw and bounded RFC6143 Hextile rectangle updates; max1920×1080, 1..60fps',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
