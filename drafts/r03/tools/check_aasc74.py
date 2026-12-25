"""FFmpeg9.1 exact AASC 24bit BGR raw/complete byte-RLE independent pictures."""
import argparse,hashlib,json,random,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for v in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+v,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
def run(cmd,b=b'',reject=False):
 r=subprocess.run(cmd,input=b,capture_output=True,timeout=60)
 assert ((r.returncode!=0 and not r.stdout) if reject else r.returncode==0),(cmd,r.stderr[:450])
 return r.stdout
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
for v,t in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((t+' version 9.1 ').encode())
def avi(w,h,p):
 def ck(t,b):return t+struct.pack('<I',len(b))+b+b'\0'*(len(b)%2)
 def ls(t,b):return ck(b'LIST',t+b)
 tag=b'AASC';avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(p),w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',tag,0,0,0,0,1,25,0,1,len(p),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,24,tag,0,0,0,0,0)
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',p)))
def generate(w,h,mode):
 rng=random.Random(w*h);row=w*3;stride=(row+3)//4*4
 if mode=='raw':
  rows=[bytes(rng.randrange(256) for _ in range(row)) for _ in range(h)]
  return bytes(4)+b''.join(r+bytes([0x99])*(stride-row) for r in rows[::-1]),b''.join(rows)
 packet=bytearray(b'\x01\0\0\0');rows=[]
 for y in range(h):
  written=bytearray()
  while len(written)<row:
   left=row-len(written)
   repeat=left<3 or mode=='repeat' or mode.startswith('mixed') and rng.randrange(2)==0
   if repeat:
    count=min(left,255 if mode=='repeat' else rng.randrange(1,256));v=rng.randrange(256)
    packet.extend([count,v]);written.extend([v]*count)
   else:
    count=min(left,255 if mode=='literal' else rng.randrange(3,256));values=bytes(rng.randrange(256) for _ in range(count))
    packet.extend([0,count]);packet.extend(values);packet.extend(bytes(count%2));written.extend(values)
  rows.append(bytes(written))
  if not(mode=='mixed-eop' and y==h-1):packet.extend([0,0])
 packet.extend([0,1]);return bytes(packet),b''.join(rows[::-1])
cases=[];reject=0
for w,h in [(1,1),(3,5),(8,8),(85,3),(86,4),(257,13),(640,360)]:
 for mode in ('raw','repeat','literal','mixed','mixed-eop'):
  packet,expected=generate(w,h,mode);env=avi(w,h,packet)
  meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height,pix_fmt','-show_data_hash','SHA256','-of','json','pipe:'],env))
  st=meta['streams'][0]
  assert (st['codec_name'],st['width'],st['height'],st['pix_fmt'])==('aasc',w,h,'bgr24') and meta['packets'][0]['data_hash']=='SHA256:'+sha(packet)
  raw=run([a.ffmpeg,'-v','error','-xerror','-i','pipe:','-frames:v','1','-pix_fmt','bgr24','-f','rawvideo','pipe:'],env)
  assert raw==expected,(w,h,mode)
  cmd=[a.candidate,'video-decode','aasc','bgr24',str(w),str(h)]
  assert run(cmd,packet)==raw
  for bad in [packet[:-1],packet+b'0',b'\x02'+packet[1:],b'\x01\0\0\0\0\x02\0\0\0\x01',b'\x01\0\0\0\0\x01']:
   run(cmd,bad,True);reject+=1
  run([a.candidate,'video-decode','aasc','rgb24',str(w),str(h)],packet,True);reject+=1
  cases.append(dict(w=w,h=h,mode=mode,packet=sha(packet),raw=sha(raw)))
print(json.dumps(dict(profile='Autodesk AASC 24bit BGR complete raw/byte-RLE intra independent frame; bottom-up, no delta holes, palette, AAS4 or 16bit',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
