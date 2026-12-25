"""HDR RGBE and finite JPEG XL box framing vs pinned FFprobe."""
import argparse,hashlib,json,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(list(map(str,cmd)),input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
cases=[];reject=[];saved={}
def oracle(codec,wire):
 q=json.loads(run([a.ffprobe,'-v','error','-f',codec+'_pipe','-show_packets','-show_entries','packet=size,flags,data_hash','-show_data_hash','SHA256','-of','json','pipe:0'],wire));out=[];pos=0
 for p in q['packets']:
  n=int(p['size']);v=wire[pos:pos+n];assert p['flags']=='K__' and p['data_hash']=='SHA256:'+sha(v);out.append(v);pos+=n
 assert pos==len(wire);return out
def compare(codec,label,wire,records):
 assert oracle(codec,wire)==[q[0]for q in records]
 expected=b''.join(struct.pack('<IIIB',len(v),w,h,form)+v for v,w,h,form in records)
 for n in (1,7,13,39,40,128,65536):
  got=run([a.candidate,'hdr-jxl-parse77',codec,str(n)],wire);assert got==expected,(codec,label,n)
  cases.append([codec,label,n,len(records),sha(got)])
for w,h in ((5,13),(7,5),(8,9),(19,13),(128,17),(257,19)):
 raw=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc=size={w}x{h}','-frames:v','2','-pix_fmt','gbrpf32le','-c:v','hdr','-threads','1','-f','image2pipe','pipe:1'])
 seq=oracle('hdr',raw);assert len(seq)==2
 compare('hdr',[w,h],raw,[(v,w,h,int(w>=8))for v in seq])
 rgb=run([a.ffmpeg,'-v','error','-xerror','-f','hdr_pipe','-i','pipe:0','-pix_fmt','gbrpf32le','-f','rawvideo','pipe:1'],raw);assert len(rgb)==w*h*3*4*2
 saved['hdr'+str(w)]=seq[0]
# Hand-authored RGBE RLE exercises max literal/run lengths and canonical magic.
w,h=128,2;head=b'#?RADIANCE\n# test\nFORMAT=32-bit_rle_rgbe\n\n-Y 2 +X 128\n'
row=b'\2\2\0\x80'+(b'\xff\x20\x81\x20')+(b'\x80'+bytes(range(128)))+(b'\xff\x30\x81\x30')+(b'\xff\x80\x81\x80')
v=head+row*h
assert len(run([a.ffmpeg,'-v','error','-xerror','-f','hdr_pipe','-i','pipe:0','-pix_fmt','gbrpf32le','-f','rawvideo','pipe:1'],v))==w*h*3*4
compare('hdr','hand-authored-RLE',v+v,[(v,w,h,1)]*2);saved['manual']=v
# System libjxl is fixture generator/independent decoder only; pinned FFprobe
# independently parses the finite jxlc box envelopes.
gen=Path('/usr/bin/ffmpeg');gen_sha=sha(gen.read_bytes());gen_version=run([gen,'-version']).decode().splitlines()[0]
def box(t,s):return struct.pack('>I',len(s)+8)+t+s
def wrap(v):return box(b'JXL ',b'\r\n\x87\n')+box(b'ftyp',b'jxl '+bytes(4)+b'jxl ')+box(b'jxlc',v)
for w,h in ((19,13),(32,30),(64,48)):
 for fmt in ('rgb24','rgba','gray'):
  for distance in (0,1):
   raw=run([gen,'-v','error','-f','lavfi','-i',f'testsrc=size={w}x{h}','-frames:v','2','-pix_fmt',fmt,'-c:v','libjxl','-effort','1','-distance',distance,'-threads','1','-f','image2pipe','pipe:1'])
   seq=oracle('jpegxl',raw);assert len(seq)==2
   wrapped=[wrap(v) for v in seq];compare('jpegxl',[w,h,fmt,distance],b''.join(wrapped),[(v,0,0,2)for v in wrapped])
   for v,q in zip(seq,wrapped):
    cmd=[gen,'-v','error','-f','image2pipe','-c:v','libjxl','-i','pipe:0','-frames:v','1','-pix_fmt','rgb24','-f','rawvideo','-threads','1','pipe:1']
    dec=run(cmd,v);assert len(dec)==w*h*3 and run(cmd,q)==dec
   saved['jxl']=wrapped[0]
b=saved['hdr19'];f=saved['hdr5'];q=saved['jxl'];r=saved['manual'];off=r.index(b'\2\2\0\x80')
def change(b,o,v):return b[:o]+v+b[o+len(v):]
for codec,neg in [('hdr',[('empty',b''),('magic',change(b,0,b'X')),('format',b.replace(b'32-bit_rle_rgbe',b'32-bit_rle_xyze')),('geometry',b.replace(b'+X 19',b'-X 19')),('width',change(r,off+3,b'\x7f')),('rle-zero',change(r,off+4,b'\0')),('rle-overrun',change(r,off+6,b'\x82')),('flat-old-repeat',change(f,f.index(b'+X 5\n')+5,b'\1\1\1')),('truncated',b[:-1]),('tail',b+b'x'),('long-header',b'#?RGBE\n#'+b'a'*4096)]),('jpegxl',[('empty',b''),('signature',change(q,4,b'X')),('brand',change(q,20,b'X')),('size0',change(q,32,bytes(4))),('extended',change(q,32,struct.pack('>I',1))),('fragment',change(q,36,b'jxlp')),('codestream',change(q,40,b'\0')),('truncated',q[:-1]),('tail',q+b'x')])]:
 for label,v in neg:
  for n in (1,13,65536):
   r=subprocess.run([a.candidate,'hdr-jxl-parse77',codec,str(n)],input=v,capture_output=True,timeout=10);assert r.returncode and not r.stdout,(codec,label);reject.append([codec,label,n])
print(json.dumps(dict(profile='Radiance RGBE canonical -Y/+X flat width<8 and new component RLE, JPEG XL finite signature/ftyp/jxlc container only with codestream signature; no jxlp/metadata/raw bitstream parser or JXL geometry decoding',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,generator_sha=gen_sha,generator_version=gen_version,cases=cases,reject=reject)))
