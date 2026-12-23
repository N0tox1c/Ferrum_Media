import argparse, hashlib, pathlib, subprocess, random, math
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg'):
 p.add_argument('--'+n,type=pathlib.Path,required=True)
 p.add_argument('--'+n+'-sha',required=True)
a=p.parse_args()
fm=a.candidate.resolve(strict=True);ff=a.ffmpeg.resolve(strict=True)
for n,path in [('candidate',fm),('ffmpeg',ff)]:
 assert hashlib.sha256(path.read_bytes()).hexdigest()==getattr(a,n+'_sha')
assert subprocess.check_output([ff,'-version']).startswith(b'ffmpeg version 9.1 ')
print('candidate',a.candidate_sha,'reference',a.ffmpeg_sha)
rng=random.Random(652133)
for c in ['mpeg1video','mpeg2video']:
 for w,h in [(32,240),(256,16),(176,144)]:
  src=rng.randbytes(3*w*h//2)
  coded=subprocess.run([fm,'video-encode',c,'yuv420p',str(w),str(h)],input=src,check=True,stdout=subprocess.PIPE).stdout
  back=subprocess.run([ff,'-v','error','-xerror','-err_detect','explode','-f','mpegvideo','-i','pipe:','-pix_fmt','yuv420p','-threads','1','-f','rawvideo','pipe:'],input=coded,check=True,stdout=subprocess.PIPE).stdout
  assert len(src)==len(back)
  d=[abs(a-b) for a,b in zip(src,back)];psnr=10*math.log10(255**2/(sum(x*x for x in d)/len(d)))
  assert max(d)<=12 and psnr>=38
  print(c,w,h,max(d),round(psnr,2))
