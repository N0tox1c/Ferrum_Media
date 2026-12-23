import re, subprocess as s, pathlib, sys, json, hashlib
from collections import Counter
codecroot=pathlib.Path('ferrum-wave15/drafts/r03')
src=(codecroot/'src/mpeg_intra_decode13.rs').read_text().split('fn level(')[1].split('(6, 1) => {')[0]
tab=[tuple(map(int,t)) for t in re.findall(r'\((\d+),\s*(\d+)\)\s*=>\s*\((\d+),\s*(\d+)\)',src)]
assert len(tab)==len(set((r,v) for n,c,r,v in tab))==111
keys=[f'{c:0{n}b}' for n,c,_,_ in tab]+['000001','10']
assert all(not x.startswith(y) for x in keys for y in keys if x!=y) and len(set(keys))==len(keys)
B=sys.argv[1];ff=sys.argv[2];W,H=128,80
def run(args,data):
 p=s.run(args,input=data,stdout=s.PIPE,stderr=s.PIPE,check=True)
 assert not p.stderr, p.stderr
 return p.stdout
def bitpack(bits):return int(bits+'0'*(-len(bits)%8),2).to_bytes((len(bits)+7)//8,'big')
def stream(codec,header,escape):
 codes=[(n,c,r,v,k) for k in (0,1) for n,c,r,v in tab]; it=iter(codes);data=bytearray(header)
 for row in range(H//16):
  data+=b'\x00\x00\x01'+bytes([row+1]);bits='010000'
  for mb in range(W//16):
   bits+='11'
   for j in range(6):
    bits+=('100' if j<4 else '00')
    t=next(it,None)
    if t:
     n,c,r,v,sign=t
     if escape:
      bits+='000001'+format(r,'06b')
      v=-v if sign else v
      bits+=(format(v%4096,'012b') if codec=='mpeg2video' else format(v%256,'08b'))
     else:bits+=f'{c:0{n}b}'+str(sign)
    bits+='10'
  data+=bitpack(bits)
 assert next(it,None) is None
 return bytes(data)+b'\x00\x00\x01\xb7'
res=[]
for codec in ('mpeg1video','mpeg2video'):
 prefix=run([B,'video-encode',codec,'yuv420p',str(W),str(H)],bytes([128])*(W*H*3//2)).split(b'\x00\x00\x01\x01',1)[0]
 vlc=stream(codec,prefix,False);esc=stream(codec,prefix,True)
 # External decoder interprets both independent syntaxes; catches wrong run/level labels.
 ref=lambda x:run([ff,'-v','error','-f','mpegvideo','-i','pipe:0','-frames:v','1','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],x)
 a,b=ref(vlc),ref(esc)
 assert a==b and len(a)==W*H*3//2,codec
 got=run([B,'video-decode',codec,'yuv420p',str(W),str(H)],vlc)
 peak=max(abs(x-y) for x,y in zip(got,a));assert len(got)==len(a) and peak<=1,(codec,peak)
 res.append(dict(codec=codec,codewords=111,signed_cases=222,component_bytes=len(a),reference_escape_equals_vlc=True,peak=peak,packet_sha256=hashlib.sha256(vlc).hexdigest()))
print(json.dumps(res,indent=2))
