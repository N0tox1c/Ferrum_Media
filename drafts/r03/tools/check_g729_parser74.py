"""G.729 native fixed-rate packet framing vs pinned independent FFprobe."""
import argparse,hashlib,json,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(cmd,input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
cases=[];reject=[]
for rate,n in ((6400,8),(8000,10)):
 for count in (1,7,20,99):
  for mode in ('zeros','variation'):
   raw=b''.join((bytes([i%64])+bytes(n-1)) if mode=='variation' else bytes(n) for i in range(count))
   opts=['-f','g729','-bit_rate',str(rate)]
   info=json.loads(run([a.ffprobe,'-v','error']+opts+['-show_packets','-show_streams','-show_entries','packet=pts,dts,duration,size,flags,data_hash:stream=codec_name,channels,sample_rate,time_base','-show_data_hash','SHA256','-of','json','pipe:0'],raw))
   st=info['streams'][0];assert (st['codec_name'],st['channels'],int(st['sample_rate']),st['time_base'])==('g729',1,8000,'1/100')
   assert len(info['packets'])==count;expected=b''
   for i,q in enumerate(info['packets']):
    v=raw[i*n:(i+1)*n];assert (q['pts'],q['dts'],q['duration'],int(q['size']),q['flags'],q['data_hash'])==(i,i,1,n,'K__','SHA256:'+sha(v))
    expected+=struct.pack('<Iqq',n,i*80,80)+v
   pcm=run([a.ffmpeg,'-v','error','-xerror']+opts+['-i','pipe:0','-f','s16le','pipe:1'],raw);assert len(pcm)==count*160
   for chunk in (1,3,7,8,10,128,65536):
    got=run([a.candidate,'g729-parse74',str(rate),str(chunk)],raw);assert got==expected
    cases.append([rate,count,mode,chunk,sha(got)])
 for label,b in [('empty',b''),('truncated',bytes(n*3-1)),('tail',bytes(n*3+1))]:
  for chunk in (1,7,65536):
   r=subprocess.run([a.candidate,'g729-parse74',str(rate),str(chunk)],input=b,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append([rate,label,chunk])
for rate in (0,4000,7290,9600):
 r=subprocess.run([a.candidate,'g729-parse74',str(rate),'1'],input=bytes(10),capture_output=True,timeout=10);assert r.returncode and not r.stdout;reject.append(['bitrate',rate])
print(json.dumps(dict(profile='G.729 fixed 6400/8000 bit-rate mono 8kHz 10ms storage frames, exact 8/10-byte extent; no SID/DTX or RTP',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
