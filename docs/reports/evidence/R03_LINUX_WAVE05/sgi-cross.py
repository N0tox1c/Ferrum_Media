import os,subprocess
from pathlib import Path
F=os.environ['R']+'/reference-rebuilt/ffmpeg';D=Path(os.environ['D']);T=os.environ.get('T',str(D/'driver'))
def run(c,b):
 r=subprocess.run(c,input=b,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=10)
 if r.returncode:raise AssertionError((c,r.stderr))
 return r.stdout
assert b'ffmpeg version 9.1' in run([F,'-version'],b'')
n=0;observed=set()
for fmt,c in [('gray',1),('rgb24',3)]:
 for w,h in [(1,1),(3,7),(127,6),(128,31),(257,174)]:
  for flat in (False,True):
   src=bytes(1+i%c for i in range(w*h*c)) if flat else bytes((i*69+5*(i//(w*c)))%251 for i in range(w*h*c))
   rust=lambda op,v:run([T,'video-'+op,'sgi',fmt,str(w),str(h)],v)
   for rle in (0,1):
    r=run([F,'-v','error','-f','rawvideo','-pix_fmt',fmt,'-s',f'{w}x{h}','-i','pipe:0','-frames:v','1','-c:v','sgi','-rle',str(rle),'-f','image2pipe','pipe:1'],src)
    assert r[2]==rle and rust('decode',r)==src;n+=1
   ours=rust('encode',src);observed.add(ours[2]);(D/'check.sgi').write_bytes(ours)
   ref=run([F,'-v','error','-i',str(D/'check.sgi'),'-frames:v','1','-pix_fmt',fmt,'-f','rawvideo','pipe:1'],b'')
   assert ref==src;n+=1
print(n,'real 9.1 cross-reads passed, encoded storage modes',sorted(observed))
