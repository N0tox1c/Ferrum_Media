"""G.723.1 30 ms packet framing vs pinned FFprobe, generated speech/noise and zero codewords."""
import argparse,hashlib,json,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(cmd,input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
cases=[];reject=[];saved=[]
for src in ('anoisesrc=r=8000:d=0.36:seed=70','sine=frequency=997:r=8000:d=0.36','anullsrc=r=8000:cl=mono:d=0.36'):
 b=run([a.ffmpeg,'-v','error','-f','lavfi','-i',src,'-ac','1','-c:a','g723_1','-b:a','6300','-f','g723_1','pipe:1'])
 seq=[b[i:i+24] for i in range(0,len(b),24)];assert len(seq)==12 and all(q[0]&3==0 and len(q)==24 for q in seq)
 low=b'\1'+bytes(19);sid=b'\2'+bytes(3);no=b'\3'
 for label,frames in [('speech',seq),('mixed',seq[:3]+[low,sid,no,no,low]+seq[3:]),('sid-no-transmit',seq[:2]+[sid,no]*20+seq[2:]),('low-rate',[low]*12)]:
  wire=b''.join(frames)
  info=json.loads(run([a.ffprobe,'-v','error','-f','g723_1','-show_packets','-show_streams','-show_entries','packet=size,pts,dts,duration,flags,data_hash:stream=codec_name,channels,sample_rate,time_base','-show_data_hash','SHA256','-of','json','pipe:0'],wire))
  st=info['streams'][0];assert (st['codec_name'],st['channels'],int(st['sample_rate']),st['time_base'])==('g723_1',1,8000,'1/8000')
  expected=b''
  assert len(info['packets'])==len(frames)
  for i,(p,q) in enumerate(zip(info['packets'],frames)):
   assert (int(p['size']),p['pts'],p['dts'],p['duration'],p['flags'],p['data_hash'])==(len(q),240*i,240*i,240,'K__','SHA256:'+sha(q))
   expected+=struct.pack('<IqqB',len(q),240*i,240,q[0]&3)+q
  pcm=run([a.ffmpeg,'-v','error','-xerror','-f','g723_1','-i','pipe:0','-f','s16le','pipe:1'],wire);assert len(pcm)==len(frames)*480
  for n in (1,3,7,23,24,128,65536):
   got=run([a.candidate,'g723-parse70',str(n)],wire);assert got==expected
   cases.append([src,label,n,len(frames),sha(got)])
 saved.append(b)
for label,wire in [('empty',b''),('truncated-high',saved[0][:-1]),('truncated-low',b'\1'+bytes(18)),('truncated-sid',b'\2'+bytes(2)),('reserved-no-data',b'\xff'),('noncanonical-no-data',b'\x07'),('concat-bad',saved[1]+b'\x01')]:
 for n in (1,7,65536):
  r=subprocess.run([a.candidate,'g723-parse70',str(n)],input=wire,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append([label,n])
print(json.dumps(dict(profile='G.723.1 8kHz mono 24/20/4/1 byte speech/SID/no-transmission storage framing (30 ms) with canonical no-transmission 0x03; no compressed speech validation',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
