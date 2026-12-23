import os,sys,pathlib,subprocess,random,hashlib,zlib,json,struct,itertools
p=pathlib.Path(__file__).parent
records=[]
def call(exe,args,data):
 r=subprocess.run([exe,*map(str,args)],input=data,capture_output=True,timeout=12)
 assert r.returncode==0,(args,r.stderr[:800])
 return r.stdout
def h(b):return hashlib.sha256(b).hexdigest()
strategies=[('auto',zlib.Z_DEFAULT_STRATEGY),('fixed',zlib.Z_FIXED),('huffman',zlib.Z_HUFFMAN_ONLY),('rle',zlib.Z_RLE),('filtered',zlib.Z_FILTERED)]
rng=random.Random(3106303)
for size in [0,1,2,3,7,19,65,257,511,4097,32768,65535,65536,131073]:
 for typ in ['random','substr','tiled']:
  if typ=='random':src=rng.randbytes(size)
  elif typ=='substr':
   words=[rng.randbytes(rng.randint(1,16)) for i in range(7)]
   src=b''.join(rng.choice(words) for _ in range(size+1))[:size]
  else:src=bytes((i%7)**2 for i in range(size))
  native=call(p/'zref',['enc'],src);assert zlib.decompress(native)==src
  records.append(dict(dir='native-to-python',size=size,typ=typ,sha=h(native)))
  for k,(name,strategy) in enumerate(strategies):
   level=0 if k==1 and size%2 else 1+(k*2)
   wbits=9+k
   compressor=zlib.compressobj(level,zlib.DEFLATED,wbits,8,strategy)
   cut=size//3
   ref=compressor.compress(src[:cut])+compressor.flush(zlib.Z_SYNC_FLUSH)+compressor.compress(src[cut:])+compressor.flush()
   decoded=call(p/'zref',['dec',size],ref);assert decoded==src,(size,typ,name)
   records.append(dict(dir='python-to-native',size=size,typ=typ,strategy=name,level=level,window=wbits,sha=h(ref)))
# Test the public binary: native PNG -> Python independent row reconstruction;
# build a second PNG with an independent filtered/RLE stream -> actual tool.
def chunk(tag,b):
 return struct.pack('>I',len(b))+tag+b+struct.pack('>I',zlib.crc32(tag+b)&0xffffffff)
def rows_from_filters(data,w,h,bpp):
 rowbytes=w*bpp;prior=bytes(rowbytes);start=0;out=bytearray()
 for y in range(h):
  t=data[start];start+=1;raw=bytearray(data[start:start+rowbytes]);start+=rowbytes
  for x in range(rowbytes):
   a=raw[x-bpp] if x>=bpp else 0;b=prior[x];c=prior[x-bpp] if x>=bpp else 0
   q=a+b-c;pa,pb,pc=abs(q-a),abs(q-b),abs(q-c)
   pred=[0,a,b,(a+b)//2, a if pa<=pb and pa<=pc else b if pb<=pc else c][t]
   raw[x]=(raw[x]+pred)&255
  prior=raw;out+=raw
 return bytes(out)
for pix,bpp,coltype in [('rgb24',3,2),('rgba',4,6),('gray',1,0)]:
 for width,height in [(7,3),(128,73)]:
  src=bytes((i//21+3*i)%91 for i in range(width*height*bpp))
  cli=p/'target/release/fm-codec-fixture'
  coded=call(cli,['video-encode','png',pix,width,height],src)
  assert coded.startswith(b'\x89PNG\r\n\x1a\n');off=8;compressed=bytearray()
  while off<len(coded):
   n=struct.unpack_from('>I',coded,off)[0];t=coded[off+4:off+8];b=coded[off+8:off+8+n]
   if t==b'IDAT':compressed+=b
   off+=12+n
  assert rows_from_filters(zlib.decompress(compressed),width,height,bpp)==src
  raw=b''.join(b'\0'+src[y*width*bpp:(y+1)*width*bpp] for y in range(height))
  head=struct.pack('>IIBBBBB',width,height,8,coltype,0,0,0)
  png=b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',head)+chunk(b'IDAT',zlib.compress(raw,9))+chunk(b'IEND',b'')
  assert call(cli,['video-decode','png',pix,width,height],png)==src
  records.append(dict(dir='both-PNG-CLI',pixel=pix,width=width,height=height,input=h(src)))
(p/'differential.json').write_text(json.dumps({'python_zlib':zlib.ZLIB_RUNTIME_VERSION,'cases':records},indent=1)+'\n')
from collections import Counter
print(zlib.ZLIB_RUNTIME_VERSION,dict(Counter(r['dir'] for r in records)), 'PASS')
