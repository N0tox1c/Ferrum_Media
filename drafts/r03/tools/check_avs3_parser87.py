"""AVS3 raw start-code envelope boundary/flags oracle. Authored opaque
header and picture/slice bodies only; no decoded geometry/entropy claim."""
import argparse,hashlib,json,random,struct,subprocess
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
def unit(t,d=b''):return b'\0\0\1'+bytes([t])+d
def payload(seed,n):return random.Random(seed).randbytes(n).replace(b'\0',b'\x11')
def seq(seed):return unit(0xb0,bytes([0x22,0x20])+payload(seed,12+seed%9))
def pic(key,i,n):return unit(0xb3 if key else 0xb6,payload(i+17,3+i%11))+b''.join(unit(j%32,payload(99+i+j,n+j)) for j in range(1+i%3))
usr=unit(0xb2,b'ASCII');ext=unit(0xb5,b'\x10\x80');eos=unit(0xb1)
def compare(label,units,keys):
 wire=b''.join(units);j=json.loads(run([a.ffprobe,'-v','error','-f','avs3','-show_packets','-show_streams','-show_entries','packet=size,flags,pos,data_hash:stream=codec_name','-show_data_hash','SHA256','-of','json','pipe:0'],wire))
 assert j['streams'][0]['codec_name']=='avs3' and len(j['packets'])==len(units)
 expect=b'';pos=0
 for ref,u,key in zip(j['packets'],units,keys):
  assert (int(ref['size']),int(ref['pos']),ref['flags'],ref['data_hash'])==(len(u),pos,'K__' if key else '___','SHA256:'+sha(u)),(label,ref)
  expect+=struct.pack('<IB',len(u),key)+u;pos+=len(u)
 for c in (1,2,3,4,7,128,4096,65536):
  got=run([a.candidate,'avs3-parse87',str(c)],wire);assert got==expect,(label,c)
  cases.append([label,c,len(units),sha(got)])
for n in (1,7,128,4097):
 for seed in (1,7,20):
  s=seq(seed)
  for label,keys in [('IP',[1,0,0]),('repeat',[1,0,1,0,0]),('multi-I',[1,0,0,1,0])]:
   units=[]
   for i,key in enumerate(keys):
    prefix=s if i==0 or label=='repeat' and i==2 else b''
    if label=='multi-I' and i==0:prefix+=usr+ext
    body=pic(key,i,n)
    if label=='multi-I' and i==1:body+=usr
    units.append(prefix+body)
   compare([n,seed,label],units,keys)
   units[-1]+=eos;compare([n,seed,label+'-eos'],units,keys)
s=seq(1);i=pic(1,0,7);pb=pic(0,1,7)
for label,wire in [('empty',b''),('magic',b'x'+s+i),('no-sequence',i),('no-picture',s+usr),('first-P',s+pb),('short-sequence',unit(0xb0,b'x')+i),('empty-picture',s+unit(0xb3)),('no-slice',s+unit(0xb3,b'abc')),('slice-before-picture',s+unit(0,b'abc')+i),('empty-slice',s+i+unit(1)),('changed-sequence',s+i+seq(2)+i),('truncated-prefix',s+i+b'\0\0\1'),('unknown-code',s+i+unit(0xb4,b'x')),('EOS-body',s+i+unit(0xb1,b'x')),('EOS-follow',s+i+eos+pb),('empty-user',s+i+unit(0xb2))]:
 for c in (1,7,65536):
  q=subprocess.run([a.candidate,'avs3-parse87',str(c)],input=wire,capture_output=True,timeout=15);assert q.returncode and not q.stdout,(label,c);reject.append([label,c])
print(json.dumps(dict(profile='AVS3 raw Annex-B start-code envelope: stable opaque sequence body, I/PB picture boundary/key, one/more opaque slices, user/extension and optional final EOS. Authored opaque technical bodies; no normative sequence geometry, decoded validity or entropy claim.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
