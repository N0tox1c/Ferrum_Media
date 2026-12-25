"""HEVC dual-layer NAL demux vs pinned FFmpeg dovi_split. Synthetic BL/EL HEVC tracks only."""
import argparse,hashlib,json,re,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.check_output(list(map(str,cmd)),input=b,stderr=subprocess.PIPE,timeout=60)
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version']).startswith((k+' version 9.1 ').encode())
cases=[];reject=[]
def unpack(b):
 o=[]
 while b:
  n=struct.unpack_from('>I',b)[0];assert 0<n<=524288 and len(b)>=4+n;o.append(b[4:4+n]);b=b[4+n:]
 return o
def nal(b):
 m=list(re.finditer(b'\x00\x00\x00?\x01',b));assert m and m[0].start()==0
 return [b[v.end():m[i+1].start()if i+1<len(m)else len(b)] for i,v in enumerate(m)]
def encode(w,h,n,seed):
 raw=b''.join(bytes(16+(x*2+y*3+i*2+seed)%220 for y in range(h) for x in range(w))
       +bytes(32+(x*3+y*2+i+seed)%188 for y in range(h//2) for x in range(w//2))
       +bytes(48+(x*2-y*3-i+seed)%173 for y in range(h//2) for x in range(w//2)) for i in range(n))
 return unpack(run([a.candidate,'hevc-sequence-encode',w,h,n],raw))
def decode(b):return run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','hevc','-i','pipe:0','-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:1'],b)
for w,h,n in ((32,32,3),(64,48,5),(128,96,7)):
 base=encode(w,h,n,7);enh=encode(w,h,n,43);assert len(base)==len(enh)==n
 bl=decode(b''.join(base));el=decode(b''.join(enh));assert len(bl)==len(el)==w*h*3//2*n and bl!=el
 for pattern in ('three','mixed','base-only','dual-no-rpu'):
  stream=b''
  for i,(l,r) in enumerate(zip(base,enh)):
   left=nal(l);right=nal(r)
   # Place all wrapped enhancement NALs before the last base slice.
   # The retained base VCL defines a valid raw HEVC demux access unit.
   parts=left[:-1]
   if pattern!='base-only':
    parts+= [b'\x7e\x01'+v for v in right]
   if pattern!='dual-no-rpu':parts+=[b'\x7c\x01\x19\x08'+bytes([0x80|i])]
   parts+=left[-1:]
   for j,v in enumerate(parts):stream+=(b'\0\0\0\1' if pattern=='mixed' and j%2==0 else b'\0\0\1')+v
  meta=json.loads(run([a.ffprobe,'-v','error','-f','hevc','-show_packets','-show_entries','packet=size,data_hash','-show_data_hash','SHA256','-of','json','pipe:0'],stream))
  packets=[];pos=0
  for p0 in meta['packets']:
   k=int(p0['size']);v=stream[pos:pos+k];pos+=k;assert p0['data_hash']=='SHA256:'+sha(v);packets.append(v)
  assert len(packets)==n and pos==len(stream)
  inp=b''.join(struct.pack('<I',len(v))+v for v in packets)
  for mode in ('bl','bl_rpu','el','el_rpu'):
   cmd=[a.ffmpeg,'-v','error','-f','hevc','-i','pipe:0','-map','0:v','-c','copy','-bsf:v','dovi_split=mode='+mode]
   ref=run(cmd+['-f','data','pipe:1'],stream)
   rows=run(cmd+['-f','framecrc','pipe:1'],stream).decode().splitlines();sizes=[int(v.split(',')[4])for v in rows if not v.startswith('#')]
   # Independent oracle packet sizes plus raw output data (no normalization).
   got=run([a.candidate,'dovi-split75',mode],inp);off=0;data=b'';seen=[]
   while off<len(got):
    i,k=struct.unpack_from('<QI',got,off);off+=12;assert k>0 and off+k<=len(got);seen.append(k);data+=got[off:off+k];off+=k
   assert seen==sizes and data==ref,(w,h,pattern,mode,seen,sizes)
   if mode.startswith('bl'):assert decode(ref)==bl
   elif pattern!='base-only':assert decode(ref)==el
   elif mode=='el':assert ref==b''
   cases.append([w,h,n,pattern,mode,len(ref),sha(ref)])
b=b'\0\0\1\x02\x01\x80'
def pack(v):return struct.pack('<I',len(v))+v
for label,v in [('empty',b''),('no-start',b'\x02\x01\x80'),('prefix',b'\xff'+b),('short',b'\0\0\1\x02'),('empty-nal',b+b'\0\0\1'),('forbidden',b'\0\0\1\x82\1\x80'),('layer-id',b'\0\0\1\x03\1\x80'),('temporal-id',b'\0\0\1\x02\0\x80'),('unsupported-nal',b'\0\0\1\x52\1\x80'),('short-el',b'\0\0\1\x7e\1\x80'),('inner-bad',b'\0\0\1\x7e\1\x02\0\x80'),('nested-el',b'\0\0\1\x7e\1\x7e\1\x80'),('too-many',b*4097)]:
 for mode in ('bl','el_rpu'):
  r=subprocess.run([a.candidate,'dovi-split75',mode],input=pack(v) if v else b'',capture_output=True,timeout=10);assert r.returncode and not r.stdout,(label,mode);reject.append([label,mode])
print(json.dumps(dict(profile='Dolby Vision HEVC NAL demultiplexing Annex-B layer zero type62 opaque RPU, type63 inner HEVC wrapper, four BL/EL +/- RPU modes; no actual RPU syntax/profile or configuration claim',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
