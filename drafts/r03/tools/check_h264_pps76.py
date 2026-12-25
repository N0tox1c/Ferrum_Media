"""Constrained Baseline AVC redundant PPS normalization vs pinned FFmpeg9.1."""
import argparse,hashlib,json,re,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(list(map(str,cmd)),input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('candidate','ffmpeg','ffprobe'):
 if k!='candidate':assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
cases=[];reject=[]
def pack(v):return struct.pack('<I',len(v))+v
def unpack(b):
 out=[]
 while b:
  n=struct.unpack_from('<I',b)[0];assert 0<n and len(b)>=4+n;out.append(b[4:4+n]);b=b[4+n:]
 return out
def probe(wire):
 meta=json.loads(run([a.ffprobe,'-v','error','-f','h264','-show_packets','-show_entries','packet=size,flags,data_hash','-show_data_hash','SHA256','-of','json','pipe:0'],wire));out=[];pos=0
 for p in meta['packets']:
  n=int(p['size']);v=wire[pos:pos+n];assert p['data_hash']=='SHA256:'+sha(v);out.append(v);pos+=n
 assert pos==len(wire);return out
def decode(wire):return run([a.ffmpeg,'-v','error','-xerror','-f','h264','-i','pipe:0','-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:1'],wire)
def generated(w,h,n,qp):
 cmd=[str(gen),'-v','error','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate=25','-frames:v',n,'-c:v','libx264','-profile:v','baseline','-pix_fmt','yuv420p','-x264-params',f'cabac=0:qp={qp}:keyint=4:scenecut=0:repeat-headers=1:bframes=0:weightp=0:ref=1:aud=1:threads=1','-f','h264','pipe:1']
 return run(cmd)
# The locally installed libx264 is solely a synthetic source generator;
# pinned FFmpeg 9.1 is the independent transform/decode oracle.
gen=Path('/usr/bin/ffmpeg');gen_sha=sha(gen.read_bytes());gen_version=run([gen,'-version']).decode().splitlines()[0]
def compare(w,h,label,wire,count):
 packets=probe(wire);assert len(packets)==count;inp=b''.join(pack(v)for v in packets)
 cmd=[a.ffmpeg,'-v','error','-f','h264','-i','pipe:0','-map','0:v','-c','copy','-bsf:v','h264_redundant_pps']
 ref=run(cmd+['-f','data','pipe:1'],wire)
 rows=run(cmd+['-f','framecrc','pipe:1'],wire).decode().splitlines();sizes=[int(v.split(',')[4])for v in rows if not v.startswith('#')]
 got=unpack(run([a.candidate,'h264-pps76'],inp));assert [len(v)for v in got]==sizes and b''.join(got)==ref,(w,h,label,[len(v)for v in got],sizes)
 before=decode(wire);after=decode(ref);assert before==after and len(after)==w*h*3//2*count
 assert ref!=wire
 cases.append([w,h,label,count,sha(ref),sha(after)])
for w,h in ((32,32),(64,48),(96,64)):
 for qp in (16,20,26,34,40):
  wire=generated(w,h,3,qp);compare(w,h,qp,wire,3)
 # Same-ID SPS/PPS across concatenated independently encoded GOPs;
 # original pic_init_qp changes, output canonicalization stays fixed.
 seq=[generated(w,h,3,q) for q in (20,34,16)]
 compare(w,h,'repeated-PPS-QP-change',b''.join(seq),9)
 wire=generated(w,h,8,24);compare(w,h,'repeated-PPS-same-QP',wire,8)
# Known malformed framing / unsupported syntax.
p0=probe(generated(32,32,3,20));bad=p0[0];m=list(re.finditer(b'\x00\x00\x00?\x01',bad));first_pps=next(v for v in m if bad[v.end()]&31==8)
for label,wire in [('empty',b''),('truncated-record',pack(bad)[:-1]),('tail',pack(bad)+b'x'),('missing-config',pack(p0[1])),('magic',pack(b'x'+bad)),('short-nal',pack(b'\0\0\1\x65')),('duplicate-picture',pack(bad+p0[1])),('forbidden',pack(bad[:first_pps.end()]+bytes([bad[first_pps.end()]|128])+bad[first_pps.end()+1:])),('missing-picture',pack(bad[:m[-1].start()])),('bad-sps-profile',pack(re.sub(b'\x67\x42',b'\x67\x64',bad,count=1)))]:
 r=subprocess.run([a.candidate,'h264-pps76'],input=wire,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append(label)
print(json.dumps(dict(profile='H264 Annex-B constrained baseline CAVLC I/P frame-coded, one reference/POC0 or 2, SPS/PPS ID0 in-band, canonical QP26 & identity weighting, no CABAC/B/FMO or extradata rewrite',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,generator_sha=gen_sha,generator_version=gen_version,cases=cases,reject=reject)))
