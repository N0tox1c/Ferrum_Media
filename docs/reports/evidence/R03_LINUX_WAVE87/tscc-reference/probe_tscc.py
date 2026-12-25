import os,subprocess,struct,zlib,json,hashlib
from pathlib import Path
import argparse
p=argparse.ArgumentParser()
p.add_argument('--ffmpeg',required=True);p.add_argument('--ffprobe',required=True);a=p.parse_args()
def run(cmd,b=b''):
 q=subprocess.run(cmd,input=b,capture_output=True,timeout=30)
 assert q.returncode==0,(cmd,q.stderr)
 return q.stdout
w,h=8,4;tag=b'TSCC'
def ck(t,b):return t+struct.pack('<I',len(b))+b+b'\0'*(len(b)%2)
def ls(t,b):return ck(b'LIST',t+b)
# Bottom-up RGB888 wire BGR spans, absolute span of 3 pixels has no pad
# at 24bpp, repeat spans count pixels, not bytes.
rows=[];body=b''
for y in range(h):
 r=bytes([19+y,37+y,61+y])*3+bytes([4+y,8+y,12+y])*5
 rows.append(r);body+=bytes([0,3])+r[:9]+bytes([5])+r[9:12]+b'\0\0'
key=zlib.compress(body+b'\0\1')
# Delta skip x=2,y=1; replace two pixels with a repeat, preserve suffix.
delta=zlib.compress(bytes([0,2,2,1,2,70,80,90,0,1]))
pkts=[key,delta];n=len(pkts);mx=max(map(len,pkts))
avih=struct.pack('<14I',40000,0,0,0,n,0,1,mx,w,h,0,0,0,0)
strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',tag,0,0,0,0,1,25,0,n,mx,0xffffffff,0,0,0,w,h)
strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,24,tag,0,0,0,0,0)
env=ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',b''.join(ck(b'00dc',x)for x in pkts)))
raw=run([a.ffmpeg,'-v','error','-xerror','-i','pipe:','-pix_fmt','bgr24','-f','rawvideo','pipe:'],env)
first=b''.join(rows[::-1]);second=bytearray(first);at=((h-1-1)*w+2)*3;second[at:at+6]=bytes([70,80,90])*2
assert raw==first+second,(len(raw),len(first+second))
meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height,pix_fmt','-show_data_hash','SHA256','-of','json','pipe:'],env))
assert meta['streams'][0]['codec_name']=='tscc' and [x['data_hash'] for x in meta['packets']]==['SHA256:'+hashlib.sha256(x).hexdigest()for x in pkts]
print(json.dumps(dict(profile='unqualified external TSCC1 oracle synthetic 24bit full and temporal update smoke only; no native codec yet',ffmpeg=hashlib.sha256(Path(a.ffmpeg).read_bytes()).hexdigest(),ffprobe=hashlib.sha256(Path(a.ffprobe).read_bytes()).hexdigest(),packets=[hashlib.sha256(x).hexdigest()for x in pkts],raw=hashlib.sha256(raw).hexdigest(),raw_bytes=len(raw)),indent=2))
