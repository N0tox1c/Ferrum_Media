"""Canonical ADX v3 stereo no-loop header/packet/footer framing vs pinned FFprobe."""
import argparse,hashlib,json,struct,subprocess,tempfile,fractions
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(cmd,input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
cases=[];reject=[];saved=[]
# File required: ADX demuxer uses seekability to establish sample count.
with tempfile.TemporaryDirectory() as td:
 path=Path(td)/'sample.adx'
 for rate in (8000,16000,22050,32000,44100,48000):
  for src in (f'anoisesrc=r={rate}:d=0.075:seed=70',f'sine=r={rate}:frequency=923:d=0.123'):
   run([a.ffmpeg,'-v','error','-f','lavfi','-i',src,'-ac','2','-c:a','adpcm_adx','-f','adx','-y',str(path)])
   b=path.read_bytes();count=struct.unpack_from('>I',b,12)[0];assert b[:8]==b'\x80\0\0\x20\3\x12\4\2' and len(b)==54+count//32*36
   assert b[-18:]==b'\x80\1\0\x0e'+bytes(14)
   meta=json.loads(run([a.ffprobe,'-v','error','-f','adx','-show_packets','-show_streams','-show_entries','packet=pts,dts,duration,size,flags,data_hash:stream=codec_name,channels,sample_rate,time_base','-show_data_hash','SHA256','-of','json',str(path)]))
   st=meta['streams'][0];assert (st['codec_name'],st['channels'],int(st['sample_rate']),fractions.Fraction(st['time_base']))==('adpcm_adx',2,rate,fractions.Fraction(32,rate))
   expected=b'';assert len(meta['packets'])==count//32
   for i,q in enumerate(meta['packets']):
    v=b[36+i*36:72+i*36];assert (q['pts'],q['dts'],q['duration'],int(q['size']),q['flags'],q['data_hash'])==(i,i,1,36,'K__','SHA256:'+sha(v))
    expected+=struct.pack('<IIqq',rate,count,32*i,32)+v
   for n in (1,7,18,35,36,128,65536):
    got=run([a.candidate,'adx-parse70',str(n)],b);assert got==expected
    cases.append([rate,src,n,count,sha(got)])
   saved.append(b)
b=saved[0]
def mutate(o,x):return b[:o]+x+b[o+len(x):]
for label,wire in [('empty',b''),('truncated-header',b[:35]),('truncated-body',b[:71]),('footer-short',b[:-1]),('tail',b+b'\0'),('magic',mutate(0,b'\0')),('channels',mutate(7,b'\1')),('blocksize',mutate(5,b'\x20')),('rate',mutate(8,struct.pack('>I',11025))),('samples',mutate(12,struct.pack('>I',1))),('samples-long',mutate(12,struct.pack('>I',struct.unpack_from('>I',b,12)[0]+32))),('cutoff',mutate(16,b'\0')),('version',mutate(18,b'\4')),('flags',mutate(19,b'\1')),('loop-data',mutate(20,b'\1')),('signature',mutate(30,b'x')),('scale1',mutate(36,b'\x80')),('scale2',mutate(54,b'\x80')),('footer-pad',b[:-1]+b'\1'),('concat',b+b)]:
 for n in (1,17,65536):
  r=subprocess.run([a.candidate,'adx-parse70',str(n)],input=wire,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append([label,n])
print(json.dumps(dict(profile='canonical seekable stereo CRI ADX type-3 version-3 500Hz single file, 36-byte header and sample count, 36-byte groups of 32 samples, 18-byte EOF; 6 sample rates, no mono/loop/encryption',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
