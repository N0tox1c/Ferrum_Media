import os,sys,struct,subprocess,random,json,zlib,math
from pathlib import Path
w=Path(__file__).parent;ff=Path.cwd()/'ferrum-qualification-downloads/reference-rebuilt/ffmpeg';fp=ff.parent/'ffprobe'
def call(a,b=b''):return subprocess.run(list(map(str,a)),input=b,stderr=subprocess.PIPE,stdout=subprocess.PIPE,check=True,timeout=20).stdout
def wrap(x):return (x+2**31)%2**32-2**31
class Lane:
  def __init__(s):s.co=[0]*8;s.h=[0]*8;s.adjust=[0]*8;s.lastres=0;s.prev=0;s.k=[10,10];s.sum=[16384,16384]
  def decode(s,bits):
    def take(n):return sum(next(bits)<<i for i in range(n))
    count=0
    while take(1):count+=1
    def update(j,x):
      k=s.k[j];s.sum[j]+=x-(s.sum[j]>>4)
      if k and s.sum[j]<(16<<k):s.k[j]-=1
      elif s.sum[j]>(32<<k):s.k[j]+=1
    if count:
      k=s.k[1];lower=((count-1)<<k)+take(k);val=lower+(1<<s.k[0]);update(1,lower)
    else:val=take(s.k[0])
    update(0,val);res=-(val//2) if val%2==0 else (val+1)//2
    sign=(s.lastres>0)-(s.lastres<0)
    s.co=[wrap(c+sign*v) for c,v in zip(s.co,s.adjust)]
    pred=wrap(256+sum(c*h for c,h in zip(s.co,s.h)))>>9
    x=wrap(pred+res)
    s.lastres=res
    h=s.h
    sign=lambda x:1 if x>=0 else -1
    s.adjust=s.adjust[1:5]+[sign(q)*v for q,v in zip(h[4:],[1,2,2,4])]
    d1=wrap(x-h[7]);d2=wrap(d1-h[6]);d3=wrap(d2-h[5])
    s.h=h[1:5]+[d3,d2,d1,x]
    s.prev=wrap(x+(31*s.prev//32))
    return s.prev
def packet(c,raw,rate=44100,label='p'):
  f=w/(label+'.tta');call([ff,'-v','error','-y','-f','s16le','-ar',rate,'-ac',c,'-i','pipe:0','-c:a','tta',f],raw)
  ps=json.loads(call([fp,'-v','error','-show_packets','-show_entries','packet=pts,size,pos,duration','-of','json',f]))['packets']
  return [f.read_bytes()[int(p['pos']):int(p['pos'])+int(p['size'])] for p in ps]
if __name__=='__main__':
 for c in [1,2]:
  src=[int(22000*math.sin(0.13*i+0.7*k)) for i in range(1000) for k in range(c)]
  raw=struct.pack('<%dh'%len(src),*src)
  p,=packet(c,raw,label='s'+str(c))
  crc=zlib.crc32(p[:-4]);print('size',len(p),hex(crc),p[-4:].hex())
  bits=iter((x>>i)&1 for x in p[:-4] for i in range(8))
  dec=[];ls=[Lane() for _ in range(c)]
  for i in range(len(src)//c):
    v=[s.decode(bits) for s in ls]
    if c==2:
      d,mid=v;right=mid+math.trunc(d/2);v=[right-d,right]
    dec+=v
  print('first mismatch',next(((i,a,b) for i,(a,b) in enumerate(zip(src,dec)) if a!=b),None),'pad',list(bits))
