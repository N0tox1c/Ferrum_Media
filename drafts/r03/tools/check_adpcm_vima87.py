#!/usr/bin/env python3
"""Authored SANM/VIMA packets, variable width and signed escape, FFmpeg9.1 oracle."""
import argparse,random,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

# Common IMA ADPCM step sequence (functional codec constants, also shared by
# native IMA). Independent bitstream generator computes prediction arithmetic.
STEP=[7,8,9,10,11,12,13,14,16,17,19,21,23,25,28,31,34,37,41,45,50,55,60,66,73,80,88,97,107,118,130,143,157,173,190,209,230,253,279,307,337,371,408,449,494,544,598,658,724,796,876,963,1060,1166,1282,1411,1552,1707,1878,2066,2272,2499,2749,3024,3327,3660,4026,4428,4871,5358,5894,6484,7132,7845,8630,9493,10442,11487,12635,13899,15289,16818,18500,20350,22385,24623,27086,29794,32767]
def width(i):return 4 if i<45 else 5 if i<59 else 6 if i<74 else 7
def adj(w,m):
 # Step-index ranges from independently documented VIMA format.
 runs={4:[(4,-1),(1,1),(1,2),(1,4),(1,6)],5:[(8,-1),(3,1),(2,2),(1,4),(1,5),(1,6)],6:[(16,-1),(5,1),(4,2),(3,4),(2,5),(2,6)],7:[(32,-1),(10,1),(8,2),(6,4),(4,5),(4,6)]}
 for count,delta in runs[w]:
  if m<count:return delta
  m-=count
 raise ValueError('invalid magnitude')

class Bits:
 def __init__(self):self.words=[];self.tail=0;self.held=0
 def put(self,v,n):
  self.tail=(self.tail<<n)|v;self.held+=n
  while self.held>=8:
   self.held-=8;self.words.append(self.tail>>self.held&255);self.tail&=(1<<self.held)-1
 def bytes(self):return bytes(self.words+([self.tail<<(8-self.held)] if self.held else []))

def make_packet(ch,n,pattern,indices,rng,first=None):
 p=bytearray(struct.pack('>I',n));bits=Bits();lanes=[];escapes=0;seen=set()
 for c,idx in enumerate(indices):
  v=(32766 if c==0 else -32767) if pattern=='extrema' else rng.randint(-32768,32767)
  p.append(idx^255 if c==0 and ch==2 else idx);p.extend(struct.pack('>h',v));a=[]
  for j in range(n):
   w=width(idx);seen.add(w);maxmag=(1<<(w-1))-1
   if first is not None and j==0 and c==0:code=first
   elif pattern=='zero' or (pattern=='isolate' and c==1):code=0
   elif pattern=='escapes':code=(maxmag if j%2==0 else maxmag+(1<<(w-1))) if j%3!=2 else 1
   elif pattern=='growth':code=maxmag-1
   elif pattern=='extrema':code=(maxmag-1)|(c<<(w-1))
   else:code=rng.randrange(1<<w)
   m=code&maxmag;neg=bool(code>> (w-1));bits.put(code,w)
   if m==maxmag:
    v=rng.randint(-32768,32767);bits.put(v&65535,16);escapes+=1
   elif m:
    # Compute bit-weighted magnitude using the common IMA step size.
    step=STEP[idx];term=step//(1<<(w-1))
    for k in range(w-1):
     if m&(1<<k):term+=step//(1<<(w-2-k))
    v=max(-32768,min(32767,v+(-term if neg else term)))
   a.append(v);idx=max(0,min(88,idx+adj(w,m)))
  lanes.append(a)
 p.extend(bits.bytes())
 pcm=struct.pack('<%dh'%(n*ch),*[v for row in zip(*lanes) for v in row])
 return bytes(p),pcm,escapes,seen

def chunk(tag,b):return tag+struct.pack('>I',len(b))+b

def wrap(pkts,ch,rate):
 # Public SANM header and Wave chunks. Independently authored 8x8 raw RGB565
 # video data allows ffprobe to inspect both streams; only audio is decoded.
 shdr=bytes([0,1])+struct.pack('<6HII',len(pkts),0,0,8,8,3,66667,65536)+bytes(1040)
 flhd=chunk(b'Bl16',struct.pack('<4H',0,8,8,0))+chunk(b'Wave',struct.pack('<3I',rate,ch,0))
 v=bytearray(560+128);struct.pack_into('<II',v,8,8,8);struct.pack_into('<HBB',v,16,0,0,0);struct.pack_into('<I',v,36,128)
 video=chunk(b'Bl16',bytes(v));frames=[]
 for j,p in enumerate(pkts):
  prefix=struct.pack('>II',0xffffffff,17+j) if j%2 else b''
  frames.append(chunk(b'FRME',chunk(b'Wave',prefix+p)+video))
 return chunk(b'SANM',chunk(b'SHDR',shdr)+chunk(b'FLHD',flhd)+b''.join(frames))

def pack(b):return struct.pack('<H',len(b))+b

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 def check(rate,ch,pattern,tuples):
  pkts=[x[0] for x in tuples];expect=b''.join(x[1] for x in tuples);src=wrap(pkts,ch,rate)
  doc=json.loads(run([fp,'-v','error','-f','smush','-show_packets','-show_streams','-select_streams','a:0','-show_data','-of','json','pipe:0'],src))
  s=doc['streams'][0]
  need(s['codec_name']=='adpcm_vima' and int(s['sample_rate'])==rate and s['channels']==ch and s['sample_fmt']=='s16','oracle stream identity')
  oracle_pk=[hexdump(q['data']) for q in doc['packets']]
  expected_pk=[(struct.pack('>II',0xffffffff,17+j) if j%2 else b'')+p for j,p in enumerate(pkts)]
  need(oracle_pk==expected_pk,'oracle packet identity incl extended Wave header')
  ref=run([ff,'-v','error','-xerror','-f','smush','-i','pipe:0','-map','0:a:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],src)
  need(ref==expect,f'authored expected PCM mismatch {ch=} {rate=} {pattern=}')
  native=run([fm,'vima-decode87',rate,ch,-17],b''.join(map(pack,oracle_pk)))
  need(native==ref,'native VIMA mismatch')
  need(run([fm,'vima-decode87',rate,ch,0],b''.join(map(pack,pkts)))==native,'extended header changed PCM')
  cases.append(dict(rate=rate,channels=ch,pattern=pattern,packets=len(pkts),scalar_samples=len(ref)//2,escapes=sum(x[2] for x in tuples),widths=sorted(set().union(*(x[3] for x in tuples))),wire_sha=sha(b''.join(oracle_pk)),pcm_sha=sha(ref)))
 for rate in [8000,11025,16000,22050,32000,44100,48000]:
  for ch in [1,2]:
   for pattern,n,repeat,idx in [('zero',12,3,0),('escapes',61,3,44),('growth',129,3,43),('extrema',97,3,88),('random',257,4,58),('isolate',73,2,74),('bound',4096,1,73)]:
    rng=random.Random(13790+rate+ch+n);tuples=[]
    for j in range(repeat):
     start=max(0,min(88,idx+j-1)) if pattern not in ('zero','bound') else idx
     tuples.append(make_packet(ch,n,pattern,[start,88-start][:ch],rng))
    check(rate,ch,pattern,tuples)
 # Exhaust every initial index and every possible first code, including both
 # keyframe sign forms, then adaptive continuation. Split disjoint width groups
 # to keep the fixtures bounded and reference logs manageable.
 for lo,hi in [(0,45),(45,59),(59,74),(74,89)]:
  rng=random.Random(1729+lo)
  tuples=[make_packet(1,12,'random',[idx],rng,first=code)
          for idx in range(lo,hi) for code in range(1<<width(idx))]
  check(22050,1,f'initial-index-code-sweep-{lo}-{hi-1}',tuples)
 base=make_packet(1,12,'zero',[0],random.Random(1))[0];b=pack(base)
 stereo=make_packet(2,12,'zero',[0,0],random.Random(2))[0]
 bad=[]
 for label,offset,value,channels in [('mono-stereo-flag',4,0xff,1),('mono-index',4,89,1),
      ('stereo-mono-flag',4,0,2),('stereo-left-index',4,255-89,2),('stereo-right-index',7,89,2)]:
  z=bytearray(stereo if channels==2 else base);z[offset]=value
  bad.append((label,22050,channels,0,pack(z)))
 odd=make_packet(1,13,'zero',[0],random.Random(3))[0]
 bad.extend([('empty',22050,1,0,b''),('truncated-prefix',22050,1,0,b'x'),
   ('empty-packet',22050,1,0,pack(b'')),('truncated-packet',22050,1,0,b[:-1]),('truncated-header',22050,1,0,pack(base[:6])),('truncated-extended-header',22050,1,0,pack(b'\xff'*4+b'x')),
   ('truncated-codes',22050,1,0,pack(base[:-1])),('zero-count',22050,1,0,pack(bytes(4)+base[4:])),
   ('short-count',22050,1,0,pack(struct.pack('>I',11)+base[4:])),
   ('oversize-count',22050,1,0,pack(struct.pack('>I',4097)+base[4:])),
   ('oversize-packet',22050,1,0,pack(bytes(32769))),
   ('trailing-zero-byte',22050,1,0,pack(base+b'\0')),
   ('trailing-nonzero-bits',22050,1,0,pack(odd[:-1]+bytes([odd[-1]|1]))),
   ('unknown-rate',96000,1,0,b),('channels',22050,3,0,b),
   ('clock-overflow',22050,1,2**63-2,b),('bad-tail',22050,1,0,b+b'x'),
   ('oversized-fixture',22050,1,0,bytes(256*1024+1))])
 for label,rate,ch,t,data in bad:
  res=subprocess.run([fm,'vima-decode87',str(rate),str(ch),str(t)],input=data,capture_output=True,timeout=60)
  need(res.returncode!=0 and not res.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='VIMA variable 4–7 bit mono/stereo signed16, 8/11.025/16/22.05/32/44.1/48kHz, 12–4096 samples per lane, signed keyframe escapes, explicit hint and packet bounds; no alternate IMA4, complete SANM demux or encoder.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
