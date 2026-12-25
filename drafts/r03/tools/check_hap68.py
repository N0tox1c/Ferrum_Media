"""Bounded HAP BC1/3 raw and Snappy exact FFmpeg9.1 RGBA comparison."""
import argparse,hashlib,json,random,struct,subprocess,tempfile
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
def section(t,b):return len(b).to_bytes(3,'little')+bytes([t])+b
def varint(n):return bytes([128|(n&127)])+varint(n>>7) if n>=128 else bytes([n])
def literal(b):
 n=len(b);w=((n-1).bit_length()+7)//8
 return varint(n)+(bytes([(n-1)<<2]) if n<=60 else bytes([(59+w)<<2])+(n-1).to_bytes(w,'little'))+b
def repeat(n):return varint(n)+b'\0\x59'+b''.join(bytes([((min(n-1-i,64)-1)<<2)|2,1,0]) for i in range(0,n-1,64))
cases=[];reject=0
with tempfile.TemporaryDirectory() as d:
 tmp=Path(d)/'hap.mov'
 for w,h in [(4,4),(8,8),(13,11),(64,32),(256,4)]:
  run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc=size={w}x{h}','-frames:v','1','-pix_fmt','rgb24','-c:v','rawvideo','-threads','1','-y',str(tmp)])
  base=tmp.read_bytes()
  for fmt,tag,block in [(11,b'Hap1',8),(14,b'Hap5',16)]:
   n=((w+3)//4)*((h+3)//4)*block
   for mode in (('raw','literal','copy','sweep') if w==256 else ('raw','literal','copy')):
    rng=random.Random(w*h+fmt)
    buf=bytes(rng.randrange(256) for _ in range(n)) if mode!='copy' else bytes([89])*n
    if mode=='sweep':
     parts=[]
     for i in range(64):
      c0=((i%32)<<11)|(i<<5)|(i%32)
      c1=(((63-i)%32)<<11)|((63-i)<<5)|((63-i)%32)
      color=struct.pack('<HHI',c0,c1,0xe4e4e4e4)
      alpha=bytes([i*4,255-i*4])+(sum((j%8)<<(j*3) for j in range(16))).to_bytes(6,'little')
      parts.append((alpha if fmt==14 else b'')+color)
     buf=b''.join(parts)
    wire=section(fmt|(0xa0 if mode in ('raw','sweep') else 0xb0),buf if mode in ('raw','sweep') else literal(buf) if mode=='literal' else repeat(n))
    mov=bytearray(base.replace(b'raw ',tag));at=base.index(b'mdat')+4;j=base.index(b'stsz')+8
    assert int.from_bytes(base[j:j+4],'big')>=len(wire)
    mov[at:at+len(wire)]=wire;mov[j:j+4]=len(wire).to_bytes(4,'big');tmp.write_bytes(mov)
    meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height','-show_data_hash','SHA256','-of','json',str(tmp)]))
    assert meta['streams'][0]['codec_name']=='hap' and meta['packets'][0]['data_hash']=='SHA256:'+sha(wire)
    raw=run([a.ffmpeg,'-v','error','-xerror','-i',str(tmp),'-frames:v','1','-pix_fmt','rgba','-f','rawvideo','pipe:1'])
    cmd=[a.candidate,'video-decode','hap','rgba',str(w),str(h)]
    got=run(cmd,wire)
    assert got==raw,(w,h,fmt,mode,[(i,x,y) for i,(x,y) in enumerate(zip(got,raw)) if x!=y][:24])
    for bad in [wire[:-1],wire+b'0',section(0xcb,buf),section(0xab,buf+b'0') if fmt==11 else section(0xae,buf+b'0'),section(0xb0|fmt,b'\x08\x0d\x01')]:
     run(cmd,bad,True);reject+=1
    cases.append(dict(w=w,h=h,fmt=fmt,mode=mode,wire=sha(wire),raw=sha(raw)))
print(json.dumps(dict(profile='Hap1/Hap5 raw+single Snappy BC1/BC3',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
