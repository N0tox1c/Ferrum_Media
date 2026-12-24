"""FFmpeg9.1 color metadata rewrite and native elementary frame boundaries."""
import argparse,hashlib,json,pathlib,subprocess,tempfile,struct
a=argparse.ArgumentParser()
for k in ('ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha','candidate','candidate-sha'):a.add_argument('--'+k,required=True)
a=a.parse_args();ff=a.ffmpeg;fp=a.ffprobe;fm=a.candidate
def sha(x):return hashlib.sha256(x).hexdigest()
for k in ('ffmpeg','ffprobe','candidate'):
 assert sha(pathlib.Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.run(cmd,input=b,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True,timeout=60).stdout
def read_frames(path):
 j=json.loads(run([fp,'-v','error','-show_packets','-show_data','-show_data_hash','SHA256','-of','json',str(path)]))['packets']
 out=[]
 for p in j:
  b=bytes.fromhex(''.join(i.split(':',1)[1].split('  ')[0].strip().replace(' ','') for i in p['data'].strip().splitlines()));assert len(b)==int(p['size']) and sha(b)==p['data_hash'].split(':')[1];out.append(b)
 return out
cases=[];rejected=[]
with tempfile.TemporaryDirectory() as d:
 d=pathlib.Path(d);s=d/'s.mov';t=d/'t.mov'
 for wh in ('32x32','64x48','96x80'):
  run([ff,'-v','error','-f','lavfi','-i','testsrc2=s='+wh+':r=25','-frames:v','3','-c:v','prores','-pix_fmt','yuv422p10le','-y',str(s)])
  units=read_frames(s);assert len(units)==3;blob=b''.join(units);expected=b''.join(struct.pack('<I',len(b))+b for b in units)
  for chunk in (1,3,7,32,127,4096,65536):
   assert run([fm,'prores-parse',str(chunk)],blob)==expected
   cases.append(dict(parser=wh,chunk=chunk,packets=len(units),bytes=len(blob),sha=sha(expected)))
  for p,tv,m in ((1,1,1),(9,16,9),(9,18,9),(6,1,6)):
   run([ff,'-v','error','-i',str(s),'-c','copy','-bsf:v',f'prores_metadata=color_primaries={p}:color_trc={tv}:colorspace={m}','-y',str(t)])
   ref=read_frames(t)
   for b,r in zip(units,ref):assert run([fm,'prores-metadata',str(p),str(tv),str(m)],b)==r
   cases.append(dict(metadata=wh,primaries=p,transfer=tv,matrix=m,packets=len(ref),bytes=sum(map(len,ref)),sha=sha(b''.join(ref))))
 for cmd,b,why in [(['prores-parse','0'],blob,'chunk'),(['prores-parse','17'],blob[:-1],'truncated'),(['prores-parse','7'],b'\0\0\0\x24aprh','raw'),(['prores-metadata','4','1','1'],units[0],'primaries'),(['prores-metadata','1','1','1'],units[0]+units[1],'multiple'),(['prores-metadata','1','1','1'],units[0][:-1],'packet_truncated')]:
  r=subprocess.run([fm]+cmd,input=b,capture_output=True,timeout=10);assert r.returncode and not r.stdout;rejected.append(why)
 print(json.dumps(dict(passed=len(cases),cases=cases,rejected=rejected)))
