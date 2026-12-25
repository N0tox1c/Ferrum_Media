#!/usr/bin/env python3
"""Authored Smacker DPCM packets in synthetic SMK2 wrappers, exact FFmpeg9.1."""
import argparse,random,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

class Bits:
 def __init__(self):self.b=[]
 def put(self,v,n=1):self.b.extend((v>>i)&1 for i in range(n))
 def bytes(self):return bytes(sum(x<<j for j,x in enumerate(self.b[i:i+8])) for i in range(0,len(self.b),8))

def choices(tree):
 if isinstance(tree,int):return [([],tree)]
 return [([bit]+code,value) for bit,child in enumerate(tree) for code,value in choices(child)]

def tree_write(w,t,stop=0):
 w.put(1)
 def node(t):
  if isinstance(t,int):w.put(0);w.put(t,8)
  else:w.put(1);node(t[0]);node(t[1])
 node(t);w.put(stop)

def tree_maker(shape,rng,lane):
 if shape in ('constant','bound','anchor'):return [1,255,128,127][lane]
 if shape=='variable':
  a,b,c,d=rng.sample(range(256),4);return (a,(b,(c,d)))
 depth=8 if shape=='full' else 4 if shape=='balanced' else 1
 v=iter(rng.sample(range(256),2**depth))
 def build(d):return next(v) if not d else (build(d-1),build(d-1))
 return build(depth)

def make_packet(ch,bits,shape,n,rng):
 width=bits//8;stride=ch*width
 w=Bits();w.put(1);w.put(ch==2);w.put(bits==16)
 tables=[tree_maker(shape,rng,i) for i in range(stride)]
 for t in tables:tree_write(w,t)
 poss=[choices(t) for t in tables]
 last=[rng.randrange(1<<bits) for _ in range(ch)] if shape not in ('bound','constant') else [(1<<bits)-2,1][:ch]
 for value in reversed(last):
  if bits==16:w.put(value>>8,8)
  w.put(value&255,8)
 out=bytearray()
 def output():
  for v in last:out.extend(v.to_bytes(width,'little'))
 output()
 for i in range(n-1):
  for c in range(ch):
   delta=0
   for byte in range(width):
    code,v=rng.choice(poss[c*width+byte])
    for bit in code:w.put(bit)
    delta|=v<<(byte*8)
   last[c]=(last[c]+delta)&((1<<bits)-1)
  output()
 return struct.pack('<I',len(out))+w.bytes(),bytes(out)

def video_trees():
 # A tiny separately authored 4x4 color-only video track: valid constant
 # 16-bit trees (low/high byte trees, three escapes, one leaf), TYPE=solid.
 # The audio is the only stream decoded by the qualification checker.
 b=Bits()
 for j in range(4):
  b.put(1)
  for v in [3 if j==3 else 0,1 if j==3 else 0]:tree_write(b,v)
  for v in [65535,65534,65533]:b.put(v,16)
  b.put(0);b.put(0)
 return b.bytes()

def wrap(pkts,ch,bits,rate):
 trees=video_trees();frames=[]
 for p in pkts:
  d=struct.pack('<I',len(p)+4)+p+bytes(4)
  d+=bytes((-len(d))%4);frames.append(d)
 n=len(frames)
 hd=b'SMK2'+struct.pack('<5I',4,4,n,100,0)
 hd+=struct.pack('<7I',max(int.from_bytes(p[:4],'little') for p in pkts),0,0,0,0,0,0)
 hd+=struct.pack('<5I',len(trees),16,16,16,16)
 hd+=struct.pack('<7I',0xc0000000|((ch==2)<<28)|((bits==16)<<29)|rate,*[0]*6)+bytes(4)
 need(len(hd)==104,'SMK header extent')
 return hd+struct.pack('<%dI'%n,*[len(x)|1 for x in frames])+bytes([2]*n)+trees+b''.join(frames)

def pack(b):return struct.pack('<H',len(b))+b

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 for rate in [8000,11025,22050,44100,48000]:
  for ch in [1,2]:
   for bits in [8,16]:
    for shape,count,repeat in [('anchor',1,3),('constant',19,3),('pair',117,3),('variable',199,4),('balanced',511,3),('full',721,2),('bound',32768//(ch*bits//8),1)]:
     rng=random.Random(13790+rate+ch+bits+count)
     pairs=[make_packet(ch,bits,shape,count,rng) for _ in range(repeat)]
     pkts=[p for p,x in pairs];expect=b''.join(x for p,x in pairs)
     src=wrap(pkts,ch,bits,rate)
     doc=json.loads(run([fp,'-v','error','-f','smk','-show_packets','-show_streams','-select_streams','a:0','-show_data','-of','json','pipe:0'],src))
     s=doc['streams'][0]
     need(s['codec_name']=='smackaudio' and int(s['sample_rate'])==rate and s['channels']==ch and s['sample_fmt']==('u8' if bits==8 else 's16'),'oracle stream identity')
     need([hexdump(q['data']) for q in doc['packets']]==pkts,'oracle packet identity')
     ref=run([ff,'-v','error','-xerror','-f','smk','-i','pipe:0','-map','0:a:0','-c:a','pcm_u8' if bits==8 else 'pcm_s16le','-f','u8' if bits==8 else 's16le','pipe:1'],src)
     need(ref==expect,f'authored expected PCM mismatch {ch=} {bits=} {shape=}')
     native=run([fm,'smackaud-decode86',rate,ch,bits,-17],b''.join(map(pack,pkts)))
     need(native==ref,'native Smacker mismatch')
     cases.append(dict(rate=rate,channels=ch,bits=bits,shape=shape,packets=repeat,samples_per_channel=count*repeat,scalar_samples=len(ref)//(bits//8),wire_sha=sha(b''.join(pkts)),pcm_sha=sha(ref)))
 base=make_packet(1,8,'constant',4,random.Random(1))[0];b=pack(base)
 bad=[]
 def malformed(label,tree,stop=0,present=1,flags=(1,0,0)):
  w=Bits()
  for f in flags:w.put(f)
  if present:tree_write(w,tree,stop)
  else:w.put(0)
  w.put(0x80,8)
  bad.append((label,22050,1,8,0,pack(struct.pack('<I',4)+w.bytes())))
 malformed('absent-tree',0,present=0);malformed('duplicate-leaf',(2,2));malformed('bad-tree-stop',1,stop=1)
 malformed('no-data',1,flags=(0,0,0));malformed('mismatch-stereo',1,flags=(1,1,0));malformed('mismatch-depth',1,flags=(1,0,1))
 t=255
 for i in range(33):t=(i,t)
 malformed('tree-depth',t)
 bad.extend([('empty',22050,1,8,0,b''),('truncated-prefix',22050,1,8,0,b'x'),
   ('empty-packet',22050,1,8,0,pack(b'')),('truncated-packet',22050,1,8,0,b[:-1]),('truncated-header',22050,1,8,0,pack(base[:3])),
   ('truncated-seed',22050,1,8,0,pack(base[:-1])),('zero-count',22050,1,8,0,pack(bytes(4)+base[4:])),
   ('oversize-count',22050,1,8,0,pack(struct.pack('<I',32769)+base[4:])),
   ('unaligned-count',22050,2,16,0,pack(struct.pack('<I',3)+base[4:])),
   ('oversize-packet',22050,1,8,0,pack(bytes(32769))),
   ('trailing-zero-byte',22050,1,8,0,pack(base+b'\0')),
   ('trailing-nonzero-bits',22050,1,8,0,pack(base[:-1]+bytes([base[-1]|0x80]))),
   ('unknown-rate',32000,1,8,0,b),('channels',22050,3,8,0,b),('width',22050,1,24,0,b),
   ('clock-overflow',22050,1,8,2**63-2,b),('bad-tail',22050,1,8,0,b+b'x'),
   ('oversized-fixture',22050,1,8,0,bytes(256*1024+1))])
 for label,rate,ch,bits,t,data in bad:
  res=subprocess.run([fm,'smackaud-decode86',str(rate),str(ch),str(bits),str(t)],input=data,capture_output=True,timeout=60)
  need(res.returncode!=0 and not res.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='Smacker Huffman-packed DPCM audio, mono/stereo U8/S16LE, 8/11.025/22.05/44.1/48kHz, bounded trees+packet; no Smacker demux, video, Bink or encoder.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
