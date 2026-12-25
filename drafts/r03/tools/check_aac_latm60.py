"""AAC-LC LATM/LOAS one layer fixed configuration vs pinned FFprobe 9.1."""
import argparse,hashlib,json,subprocess,struct
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,data=b''):return subprocess.check_output(cmd,input=data,stderr=subprocess.PIPE,timeout=60)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
def mux(payload):return bytes((0x56,0xe0|(len(payload)>>8),len(payload)&255))+payload
def setfield(packet,start,n,value):
 bits=f'{int.from_bytes(packet[3:],"big"):0{(len(packet)-3)*8}b}';s=bits[:start]+f'{value:0{n}b}'+bits[start+n:]
 return mux(int(s,2).to_bytes(len(s)//8,'big'))
cases=[];reject=[];saved=[]
for hz in (8000,16000,32000,44100,48000,96000):
 for ch in (1,2):
  for interval in (1,3):
   wire=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'anoisesrc=r={hz}:seed=1234','-ac',str(ch),'-frames:a','5','-c:a','aac','-b:a',str(min(192000,hz*ch*3)),'-smc-interval',str(interval),'-f','latm','pipe:1'])
   meta=json.loads(run([a.ffprobe,'-v','error','-f','loas','-show_packets','-show_streams','-show_entries','packet=size,data_hash:stream=sample_rate,channels','-show_data_hash','SHA256','-of','json','pipe:0'],wire))
   assert int(meta['streams'][0]['sample_rate'])==hz and meta['streams'][0]['channels']==ch
   frames=[];pos=0
   for q in meta['packets']:
    n=int(q['size']);f=wire[pos:pos+n];assert sha(f)==q['data_hash'].split(':')[1];frames.append(f);pos+=n
   assert pos==len(wire) and len(frames)>=5
   assert interval!=3 or any(f[3]&128 for f in frames[1:])
   expected=b''.join(struct.pack('<IIB',len(f),hz,ch)+f for f in frames)
   for n in (1,2,7,128,4096,65536):
    got=run([a.candidate,'latm-parse60',str(n)],wire);assert got==expected
    cases.append([hz,ch,interval,n,len(frames),sha(got)])
   if interval==3:saved.append(frames)
b=saved[0][0];same=saved[0][1]
for label,wire in [('empty',b''),('truncated',b[:-1]),('tail',b+b'x'),('junk-between',b+b'x'+b),('sync',b'x'+b[1:]),('zero-length',b'\x56\xe0\0'),('same-without-config',same),('config-change',b+saved[-1][0]),('mux-version',setfield(b,1,1,1)),('time-framing',setfield(b,2,1,0)),('subframes',setfield(b,3,6,1)),('programs',setfield(b,9,4,1)),('layers',setfield(b,13,3,1)),('object-type',setfield(b,16,5,5)),('freq-index',setfield(b,21,4,15)),('channels',setfield(b,25,4,0)),('frame-length-flag',setfield(b,29,1,1)),('dependency',setfield(b,30,1,1)),('extension-flag',setfield(b,31,1,1)),('frame-length-type',setfield(b,32,3,1)),('buffer-fullness',setfield(b,35,8,1)),('other-data',setfield(b,43,1,1)),('crc-present',setfield(b,44,1,1)),('zero-payload-length',setfield(b,45,8,0)),('extra-byte',mux(b[3:]+b'\0')),('padding-bit',b[:-1]+bytes([b[-1]|1]))]:
 for n in (1,7,65536):
  r=subprocess.run([a.candidate,'latm-parse60',str(n)],input=wire,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append([label,n])
print(json.dumps(dict(profile='LOAS/LATM v0 AAC-LC fixed standard frequency mono/stereo single stream/layer/raw block; payload extent and zero padding, no raw AAC syntax or timing claim',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
