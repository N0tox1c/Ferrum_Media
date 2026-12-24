import subprocess as s,struct,tempfile,pathlib,json,hashlib
base=pathlib.Path('ferrum-qualification-downloads/reference-rebuilt')
ff=str(base/'ffmpeg'); fp=str(base/'ffprobe')
assert hashlib.sha256(pathlib.Path(ff).read_bytes()).hexdigest()=="fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651"
assert hashlib.sha256(pathlib.Path(fp).read_bytes()).hexdigest()=="4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154"
class B:
 def __init__(self,x):self.x=x;self.i=0
 def take(self,n):
  assert self.i+n<=len(self.x)*8
  z=0
  for _ in range(n):z=(z<<1)|((self.x[self.i//8]>>(7-self.i%8))&1);self.i+=1
  return z
 def skip(self,n):assert self.i+n<=len(self.x)*8;self.i+=n
 def unary(self):
  n=0
  while not self.take(1):n+=1
  return n
def scan(x,n,width):
 b=B(x);assert b.take(15)==0x7ffc;b.take(1);bs=b.take(4);rate=b.take(4);a=b.take(4);b.take(4)
 x0=b.take(8);lead=0
 while x0&(0x80>>lead):lead+=1
 if lead:b.skip((lead-1)*8)
 if bs==6:b.skip(8)
 if bs==7:b.skip(16)
 if rate==12:b.skip(8)
 if rate in (13,14):b.skip(16)
 b.skip(8)
 widths=[width]*(1 if a==0 else 2)
 if a==9:widths[0]+=1
 if a in (8,10):widths[1]+=1
 hits=[]
 for ch,w in enumerate(widths):
  assert b.take(1)==0;typ=b.take(6);w-=b.unary()+1 if b.take(1) else 0
  if typ==0:b.skip(w);continue
  if typ==1:b.skip(n*w);continue
  order=typ-8 if typ<32 else typ-31
  assert order<n;b.skip(order*w)
  if typ>=32:prec=b.take(4)+1;b.skip(5+order*prec)
  par=4+b.take(2);pow=b.take(4);parts=1<<pow;per=n//parts
  assert n%parts==0 and per>=order
  if per==order:hits.append(dict(channel=ch,order=order,partitions=parts,block=n))
  for i in range(parts):
   k=b.take(par);cnt=per-order if i==0 else per
   if k==(1<<par)-1:b.skip(cnt*b.take(5))
   else:
    for _ in range(cnt):b.unary();b.skip(k)
 return hits
out=[]
with tempfile.TemporaryDirectory() as td:
 for width in (16,24,32):
  for ch,rate in ((1,44100),(2,48000)):
   n=10000;size=2 if width==16 else 4;stride=1 if width==16 else (1<<(32-width));fmt='s16le' if width==16 else 's32le';code='h' if width==16 else 'i'
   raw=struct.pack('<'+code*(n*ch),*[(((i*73+7919*c+((i%17)*31))%(1<<width))-(1<<(width-1)))*stride for i in range(n)for c in range(ch)])
   f=pathlib.Path(td)/'frame.flac';coded=s.check_output([ff,'-v','error','-f',fmt,'-ar',str(rate),'-ac',str(ch),'-i','-','-bits_per_raw_sample',str(width),'-c:a','flac','-frame_size','1024','-strict','-2','-f','flac','-'],input=raw);f.write_bytes(coded)
   info=json.loads(s.check_output([fp,'-v','error','-show_packets','-of','json',str(f)]));assert s.check_output([ff,'-v','error','-i',str(f),'-f',fmt,'-'])==raw
   for q in info['packets']:
    p,sz=int(q['pos']),int(q['size']);x=coded[p:p+sz]
    hits=scan(x,int(q['duration']),width)
    for h in hits:out.append(dict(width=width,channels=ch,rate=rate,pts=int(q['pts']),packet_sha256=hashlib.sha256(x).hexdigest(),**h))
assert out
print(json.dumps({'result':'PASS_REPRO_FFMPEG_EMITS_AND_DECODES_EQUALITY','rfc9639':'https://www.rfc-editor.org/rfc/rfc9639.html#section-9.2.7','hits':out},indent=2))
