"""FFmpeg9.1 oracle: OpusHead gain + VP9 keyframe color rewrite."""
import argparse,hashlib,json,pathlib,subprocess,tempfile,struct
a=argparse.ArgumentParser()
for k in ('ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha','producer','producer-sha','candidate','candidate-sha'):a.add_argument('--'+k,required=True)
a=a.parse_args();ff=a.ffmpeg;fp=a.ffprobe;fm=a.candidate;gen=a.producer
def sha(x):return hashlib.sha256(x).hexdigest()
for k in ('ffmpeg','ffprobe','producer','candidate'):
 assert sha(pathlib.Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.run(cmd,input=b,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True,timeout=45).stdout
def head(path):
 x=json.loads(run([fp,'-v','error','-show_streams','-show_data','-of','json',str(path)]))['streams'][0]['extradata']
 return bytes.fromhex(''.join(i.split(':',1)[1].split('  ')[0].strip().replace(' ','') for i in x.strip().splitlines()))
def pkt(path):
 b=path.read_bytes();assert b[:4]==b'DKIF';n=struct.unpack_from('<I',b,32)[0];assert len(b)==44+n;return b[44:]
cases=[];rejected=[]
with tempfile.TemporaryDirectory() as d:
 d=pathlib.Path(d);s=d/'s.ogg';t=d/'t.ogg';u=d/'u.ogg'
 for ch in ('mono','stereo'):
  run([gen,'-v','error','-f','lavfi','-i','anullsrc=r=48000:cl='+ch,'-t','0.06','-c:a','libopus','-y',str(s)])
  raw=run([ff,'-v','error','-i',str(s),'-map','0:a','-c','copy','-frames:a','1','-f','data','pipe:1'])
  run([ff,'-v','error','-i',str(s),'-c','copy','-bsf:a','opus_metadata=gain=123','-y',str(u)])
  for original in (s,u):
   h=head(original)
   for g in (-32768,-256,0,512,32767):
    run([ff,'-v','error','-i',str(original),'-c','copy','-bsf:a',f'opus_metadata=gain={g}','-y',str(t)])
    q=run([fm,'opus-gain',str(g)],h+raw);assert q==head(t)+raw
    refpkt=run([ff,'-v','error','-i',str(t),'-map','0:a','-c','copy','-frames:a','1','-f','data','pipe:1']);assert refpkt==raw
    cases.append(dict(opus=ch,gain=g,sha=sha(q)))
 for shape in ('32x32','64x48','96x80'):
  v=d/'v.ivf';w=d/'w.ivf'
  run([gen,'-v','error','-f','lavfi','-i','testsrc2=s='+shape,'-frames:v','1','-c:v','libvpx-vp9','-f','ivf','-y',str(v)])
  source=pkt(v)
  for c in (0,1,2,3,4,5):
   for r in (0,1):
    run([ff,'-v','error','-i',str(v),'-c','copy','-bsf:v',f'vp9_metadata=color_space={c}:color_range={r}','-f','ivf','-y',str(w)])
    q=run([fm,'vp9-color',str(c),str(r)],source);assert q==pkt(w)
    cases.append(dict(vp9=shape,color=c,range=r,sha=sha(q)))
 for cmd,b,why in [(['opus-gain','0'],b'bad','short'),(['opus-gain','0'],h[:18]+b'\1'+raw,'mapping'),(['opus-gain','0'],h,'missing_packet'),(['vp9-color','6','1'],source,'reserved_color'),(['vp9-color','2','0'],source[:10],'short'),(['vp9-color','2','0'],bytes([0x86])+source[1:],'inter')]:
  r=subprocess.run([fm]+cmd,input=b,capture_output=True,timeout=15);assert r.returncode and not r.stdout;rejected.append(why)
 print(json.dumps(dict(passed=len(cases),cases=cases,rejected=rejected)))
