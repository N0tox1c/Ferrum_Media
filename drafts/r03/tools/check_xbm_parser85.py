"""Canonical XBM literal framing, real synthetic FFmpeg9.1 images and
authored X11 data only; packet extent/hash and dimensions via FFprobe."""
import argparse,hashlib,json,re,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):
 q=subprocess.run(cmd,input=b,capture_output=True,timeout=60)
 assert q.returncode==0,(cmd,q.stderr[-3000:])
 return q.stdout
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
cases=[];reject=[]
def compare(label,w,h,wire,n):
 j=json.loads(run([a.ffprobe,'-v','error','-f','xbm_pipe','-show_packets','-show_streams','-show_entries','packet=size,flags,data_hash:stream=width,height','-show_data_hash','SHA256','-of','json','pipe:0'],wire))
 s=j['streams'][0];assert (s['width'],s['height'])==(w,h)
 at=0;want=b'';assert len(j['packets'])==n,(label,j)
 for p in j['packets']:
  z=int(p['size']);v=wire[at:at+z];at+=z
  assert p['flags']=='K__' and p['data_hash']=='SHA256:'+sha(v) and v.endswith(b'};\n'),(label,p)
  assert int(re.search(rb'_width\s+(\d+)',v)[1])==w and int(re.search(rb'_height\s+(\d+)',v)[1])==h
  want+=struct.pack('<III',z,w,h)+v
 assert at==len(wire)
 for c in (1,2,3,7,31,128,4096,65536):
  got=run([a.candidate,'xbm-parse85',str(c)],wire);assert got==want,(label,c)
  cases.append([label,w,h,n,c,sha(got)])
for w,h,n in ((1,1,1),(7,3,3),(8,5,4),(9,1,2),(17,19,3),(32,32,5),(65,127,3),(257,129,2),(640,480,2)):
 raw=bytes((i*73+i//13+w+h)%256 for i in range(((w+7)//8)*h*n))
 wire=run([a.ffmpeg,'-v','error','-f','rawvideo','-pixel_format','monow','-video_size',f'{w}x{h}','-framerate','1','-i','pipe:0','-c:v','xbm','-f','image2pipe','pipe:1'],raw)
 compare('encoder',w,h,wire,n)
for name in ('a','sprite_1','mouse_cursor_foo'):
 b=f'#define {name}_width 9\n#define {name}_height 2\nstatic unsigned char {name}_bits[] = {{0x12,0x01,0xFE,0x00}};\n'.encode()
 compare('authored-'+name,9,2,b*3,3)
b=b'#define a_width 9\n#define a_height 1\nstatic unsigned char a_bits[] = {0xFF,0x01};\n'
for label,wire in [('empty',b''),('partial',b[:-1]),('late-partial',b+b[:-2]),('extra-newline',b+b'\n'+b),('wrong-prefix',b.replace(b'a_height',b'b_height')),('wrong-width',b.replace(b'width 9',b'width 0')),('wrong-height',b.replace(b'height 1',b'height 999999')),('excess-raster',b.replace(b'0x01',b'0x01,0x01')),('short-raster',b.replace(b',0x01',b'')),('hex-wide',b.replace(b'0x01',b'0x100')),('expression',b.replace(b'0xFF',b'0xFF|1')),('X10-short',b.replace(b'unsigned char',b'short')),('no-semicolon',b.replace(b'};',b'}')),('extra-C',b.replace(b'};',b'}; int x;')),('trailing',b+b'x'),('nonascii',b.replace(b'0xFF',b'0x\xffF'))]:
 for c in (1,7,65536):
  q=subprocess.run([a.candidate,'xbm-parse85',str(c)],input=wire,capture_output=True,timeout=15);assert q.returncode and not q.stdout,(label,c);reject.append([label,c])
print(json.dumps(dict(profile='Canonical byte X11 XBM literal images, exact #define start and };LF end, same literal grammar as existing native decode without pixel reconstruction, strict dimensions/byte count/no X10/comment/C expression. FFmpeg9.1 real encoder and authored packet equality/dimensions.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
