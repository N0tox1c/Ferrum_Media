"""QOI and binary PNM parser oracle, generated images only."""
import argparse,hashlib,json,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(cmd,input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
def oracle(codec,wire):
 q=json.loads(run([a.ffprobe,'-v','error','-f',codec+'_pipe','-show_packets','-show_entries','packet=size,flags,data_hash','-show_data_hash','SHA256','-of','json','pipe:0'],wire))
 out=[];pos=0
 for p in q['packets']:
  n=int(p['size']);v=wire[pos:pos+n];assert p['flags']=='K__' and p['data_hash']=='SHA256:'+sha(v);out.append(v);pos+=n
 assert pos==len(wire);return out
def meta(v,w,h,form,channels,maxval):return struct.pack('<IIIBBI',len(v),w,h,form,channels,maxval)+v
cases=[];reject=[];saved={}
def compare(codec,label,wire,records):
 assert oracle(codec,wire)==[q[0] for q in records]
 expected=b''.join(meta(*q) for q in records);kind='qoi' if codec=='qoi' else 'pnm'
 for n in (1,7,13,14,53,1024,65536):
  got=run([a.candidate,'image-parse71',kind,str(n)],wire);assert got==expected,(codec,label,n)
  cases.append([codec,label,n,len(records),sha(got)])
for w,h in ((19,13),(32,30),(97,71)):
 for codec,pix,form,ch,mx in [('qoi','rgb24',0,3,255),('qoi','rgba',0,4,255),('pbm','monob',4,1,1),('pgm','gray',5,1,255),('pgm','gray16be',5,1,65535),('ppm','rgb24',6,3,255),('ppm','rgb48be',6,3,65535)]:
  raw=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc=size={w}x{h}','-frames:v','2','-pix_fmt',pix,'-c:v',codec,'-threads','1','-f','image2pipe','pipe:1'])
  seq=oracle(codec,raw);assert len(seq)==2
  if codec=='qoi':assert all(q[12:14]==bytes([ch,form]) for q in seq)
  records=[(v,w,h,form,ch,mx) for v in seq];compare(codec,[w,h,pix],raw,records);saved[codec]=seq[0]
# QOI linear colorspace and all opcode lengths (RGB, RGBA, DIFF, LUMA, INDEX, RUN).
qoi=b'qoif'+struct.pack('>II',8,1)+b'\4\1'+bytes([0xfe,1,2,3,0xff,19,23,29,100,0x6a,0xa0,0x88,0x00,0xc2])+b'\0'*7+b'\1'
assert len(run([a.ffmpeg,'-v','error','-xerror','-f','qoi_pipe','-i','pipe:0','-frames:v','1','-pix_fmt','rgba','-f','rawvideo','pipe:1'],qoi))==32
compare('qoi','all-opcodes-linear',qoi+qoi,[(qoi,8,1,1,4,255)]*2)
# Independently constructed non-full-range Netpbm with comments between fields.
for codec,fmt,ch,maxval in [('pbm',4,1,1),('pgm',5,1,17),('pgm',5,1,1000),('ppm',6,3,17),('ppm',6,3,1000)]:
 w,h=11,7;head=f'P{fmt}\n#comment\n{w} #width\n{h}'.encode()+ (b'\n' if fmt==4 else f'\n#max\n{maxval}\n'.encode())
 if fmt==4:body=bytes((i*41)%256 for i in range((w+7)//8*h))
 else:body=b''.join((i%(maxval+1)).to_bytes(2 if maxval>255 else 1,'big') for i in range(w*h*ch))
 v=head+body;assert len(run([a.ffmpeg,'-v','error','-xerror','-f',codec+'_pipe','-i','pipe:0','-frames:v','1','-pix_fmt','rgb24','-f','rawvideo','pipe:1'],v))==w*h*3
 compare(codec,['comment',maxval],v+v,[(v,w,h,fmt,ch,maxval)]*2)
q=saved['qoi'];p=saved['pgm']
def change(b,o,x):return b[:o]+x+b[o+len(x):]
for kind,neg in [('qoi',[('empty',b''),('truncated',q[:-1]),('tail',q+b'x'),('magic',change(q,0,b'x')),('zero-width',change(q,4,bytes(4))),('channels',change(q,12,b'\2')),('colorspace',change(q,13,b'\2')),('run-overrun',b'qoif'+struct.pack('>II',1,1)+b'\3\0\xfd'+b'\0'*7+b'\1'),('repeat-index',b'qoif'+struct.pack('>II',2,1)+b'\4\0\0\0'+b'\0'*7+b'\1'),('marker',q[:-1]+b'\2')]),('pnm',[('empty',b''),('truncated',p[:-1]),('tail',p+b'x'),('magic',b'P7'+p[2:]),('missing-separator',b'P51 1 255\n\0'),('negative',b'P5\n-1 1\n255\n\0'),('invalid-max',b'P5\n1 1\n0\n\0'),('high-max',b'P5\n1 1\n65536\n\0'),('range-one',b'P5\n1 1\n17\n\xff'),('range-two',b'P5\n1 1\n1000\n\xff\xff'),('header-limit',b'P5\n#'+b'x'*4096+b'\n1 1\n255\n\0'),('width-limit',b'P5\n4097 1\n255\n\0')])]:
 for label,v in neg:
  for n in (1,13,65536):
   r=subprocess.run([a.candidate,'image-parse71',kind,str(n)],input=v,capture_output=True,timeout=10);assert r.returncode and not r.stdout,(kind,label);reject.append([kind,label,n])
print(json.dumps(dict(profile='QOI structural opcode and end-marker counts, P4/P5/P6 binary header/raster framing with comments and range checks; 4096 geometry 32MiB frame cap; no entropy reconstruction or P1/2/3/P7',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
