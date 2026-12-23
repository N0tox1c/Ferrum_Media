from oracle import *
import random,sys,json
A=[230,230,230,230,307,409,512,614,768,614,512,409,307,230,230,230]
M=(2**31-1)//max(A)
def nextstep(cur,n,cap):return max(16,min(cap,cur*A[n]//256))
def predicted(codes,cap):
  d=32767
  for c in codes:d=nextstep(d,c,cap)
  return d
def measure(codes):
  v=list(codes)+[1]
  if len(v)%2:v+=[0]
  b=struct.pack('<BHhh',2,32767,0,0)+bytes(x*16+y for x,y in zip(v[::2],v[1::2]))
  pcm=read(b,1)
  return struct.unpack_from('<h',pcm,2*(2+len(codes)))[0]
rng=random.Random(434903);found=[False,False];cases=[]
for i in range(120000):
  codes=[8]*5;s=M
  while s>31000:
    c=rng.choice([0,0,0,0,0,0,0,0,0,0,4,5]);codes.append(c);s=nextstep(s,c,M)
  other=[predicted(codes,k) for k in [M-1,M+1]]
  if any(k!=s and not found[j] for j,k in enumerate(other)):
    got=measure(codes);cases.append(dict(path=''.join(format(c,'x') for c in codes),under=other[0],predicted=s,over=other[1],measured=got))
    print(cases[-1]);assert got==s
    for j,k in enumerate(other):found[j]|=k!=s
  if all(found):break
assert all(found)
(Path(__file__).parent/'bound.json').write_text(json.dumps(dict(cap=M,cases=cases),indent=2))
