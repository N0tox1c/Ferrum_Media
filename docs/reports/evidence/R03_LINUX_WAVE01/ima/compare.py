import os,subprocess,struct,math,sys,hashlib
from pathlib import Path
w=Path(__file__).parent; ff=Path.cwd()/'ferrum-qualification-downloads/reference-rebuilt/ffmpeg'; rust=sys.argv[1]
def run(a,raw=None):return subprocess.check_output(list(map(str,a)),input=raw,stderr=subprocess.PIPE)
for c in [1,2]:
  align=256;n=1+(align-4*c)//(4*c)*8
  pcm=struct.pack('<'+'h'*(n*2*c),*(int(22000*math.sin(0.13*i+0.4*j)) for i in range(n*2) for j in range(c)))
  wav=w/f'cmp-{c}.wav'
  if not wav.exists():run([ff,'-v','error','-nostdin','-f','s16le','-ar',8000,'-ac',c,'-i','pipe:0','-c:a','adpcm_ima_wav','-block_size',align,wav],pcm)
  blob=wav.read_bytes();p=12
  while blob[p:p+4]!=b'data':s=struct.unpack_from('<I',blob,p+4)[0];p+=8+s+(s%2)
  enc=blob[p+8:p+8+512]
  got=b''.join(run([rust,'decode','adpcm_ima_wav',8000,c],enc[i:i+align]) for i in [0,256])
  want=run([ff,'-v','error','-i',wav,'-f','s16le','-c:a','pcm_s16le','pipe:1'])
  x=struct.unpack('<'+'h'*(len(got)//2),got);y=struct.unpack('<'+'h'*(len(want)//2),want)
  print('channels',c,'scalars',len(x),'first diff',next(((i,l,r)for i,(l,r) in enumerate(zip(x,y)) if l!=r),None),'max delta',max(abs(l-r) for l,r in zip(x,y)),'match',got==want,'reference sha256',hashlib.sha256(want).hexdigest())
