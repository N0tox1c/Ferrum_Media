import re, subprocess as s, pathlib, sys, json, hashlib
root=pathlib.Path('ferrum-wave16/drafts/r03');src=(root/'src/mpeg_intra_decode13.rs').read_text().split('fn level_one(')[1].split('fn block(')[0]
tab=[tuple(map(int,t)) for t in re.findall(r'\((\d+),\s*(\d+)\)\s*=>\s*\((\d+),\s*(\d+)\)',src)]
assert len(tab)==len(set((r,v) for n,c,r,v in tab))==111
keys=[f'{c:0{n}b}' for n,c,_,_ in tab]+['000001','0110'];assert all(not x.startswith(y) for x in keys for y in keys if x!=y) and len(set(keys))==len(keys)
B,ff=sys.argv[1:];W,H=128,80
def run(args,data):
 p=s.run(args,input=data,stdout=s.PIPE,stderr=s.PIPE,check=True)
 assert not p.stderr, p.stderr
 return p.stdout
def bitpack(bits):return int(bits+'0'*(-len(bits)%8),2).to_bytes((len(bits)+7)//8,'big')
def stream(header,escape):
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
      bits+=format(v%4096,'012b')
     else:bits+=f'{c:0{n}b}'+str(sign)
    bits+='0110'
  data+=bitpack(bits)
 assert next(it,None) is None
 return bytes(data)+b'\x00\x00\x01\xb7'
codec='mpeg2video'
prefix=run([ff,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{W}x{H}','-r','25','-i','pipe:0','-frames:v','1','-q:v','5','-intra_vlc','1','-slices',str(H//16),'-threads','1','-c:v',codec,'-f',codec,'pipe:1'],bytes([128])*(W*H*3//2)).split(b'\x00\x00\x01\x01',1)[0]
vlc=stream(prefix,False);esc=stream(prefix,True)
ref=lambda x:run([ff,'-v','error','-xerror','-f','mpegvideo','-i','pipe:0','-frames:v','1','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],x)
a,b=ref(vlc),ref(esc)
assert a==b and len(a)==W*H*3//2
got=run([B,'video-decode',codec,'yuv420p',str(W),str(H)],vlc)
peak=max(abs(x-y) for x,y in zip(got,a));assert len(got)==len(a) and peak<=1,peak
print(json.dumps(dict(codec=codec,codewords=111,signed_cases=222,component_bytes=len(a),reference_escape_equals_vlc=True,peak=peak,packet_sha256=hashlib.sha256(vlc).hexdigest()),indent=2))
