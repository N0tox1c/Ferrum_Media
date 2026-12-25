"""FFmpeg9.1 trace_headers bit-offset/width/name/value equality on real
synthetically encoded MPEG-2 Main progressive 4:2:0 packet streams."""
import argparse,hashlib,json,re,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):
 q=subprocess.run(cmd,input=b,capture_output=True,timeout=60)
 assert q.returncode==0,(cmd,q.stderr[-3000:])
 return q.stdout,q.stderr
for k in ('ffmpeg','ffprobe'):assert run([getattr(a,k),'-version'])[0].startswith((k+' version 9.1 ').encode())
cases=[];reject=[]
packet=re.compile(rb'\[trace_headers @ [^\]]+\] Packet: (\d+) bytes')
field=re.compile(rb'\[trace_headers @ [^\]]+\] (\d+)\s+([^\s]+)\s+([01]+) = (\d+)\s*$')
def rec(b):return struct.pack('<I',len(b))+b
def compare(label,wire):
 raw,logs=run([a.ffmpeg,'-hide_banner','-nostdin','-loglevel','info','-f','mpegvideo','-i','pipe:0','-map','0:0','-c','copy','-bsf','trace_headers','-f','data','pipe:1'],wire)
 assert raw==wire,label
 p=json.loads(run([a.ffprobe,'-v','error','-f','mpegvideo','-show_packets','-show_entries','packet=size,pos,data_hash','-show_data_hash','SHA256','-of','json','pipe:0'],wire)[0])
 groups=[];sizes=[]
 for line in logs.splitlines():
  m=packet.search(line)
  if m:sizes.append(int(m[1]));groups.append([]);continue
  m=field.search(line)
  if m and groups:
   offset,name,bits,value=m.groups();assert int(bits,2)==int(value)
   groups[-1].append(b'%d %d %s %d\n'%(int(offset),len(bits),name,int(value)))
 assert len(groups)==len(p['packets'])==len(sizes)
 at=0;inp=b'';want=b'';packets=[]
 for row,n,fields in zip(p['packets'],sizes,groups):
  v=wire[at:at+n];assert len(v)==n and int(row['size'])==n and int(row['pos'])==at and row['data_hash']=='SHA256:'+sha(v),(label,row,n)
  assert len(fields)>0;diag=b''.join(fields);inp+=rec(v);want+=rec(diag)+rec(v);packets.append(v);at+=n
 assert at==len(wire)
 got=run([a.candidate,'trace-mpeg2-85'],inp)[0]
 assert got==want,(label,len(got),len(want))
 cases.append([label,len(groups),sum(map(len,groups)),sha(got)])
 return packets
last=None
for w,h,r in ((32,32,24),(64,48,25),(80,48,30),(128,96,50),(320,240,25),(720,576,25)):
 for bf,q,g in ((0,2,4),(1,5,5),(2,12,6)):
  wire=run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'testsrc2=s={w}x{h}:r={r}','-frames:v','12','-c:v','mpeg2video','-bf',str(bf),'-g',str(g),'-q:v',str(q),'-f','mpeg2video','pipe:1'])[0]
  last=compare(f'{w}x{h}-{r}-b{bf}-q{q}',wire)
  compare(f'{w}x{h}-{r}-b{bf}-q{q}-end',wire+b'\0\0\1\xb7')
def mutate(b,at,value):return b[:at]+bytes([value])+b[at+1:]
v=last[0];find=lambda code:v.index(b'\0\0\1'+bytes([code]))
s=find(0xb3);e=find(0xb5);g=find(0xb8);p0=find(0x00);slice0=find(0x01);pe=v.index(b'\0\0\1\xb5',e+4)
for label,wire in [
 ('empty',b''),('truncated-record',rec(v)[:-1]),('bad-prefix',rec(mutate(v,0,9))),('non-sequence-first',rec(last[1])),
 ('sequence-marker',rec(mutate(v,s+10,v[s+10]&~0x20))),('matrix-flag',rec(mutate(v,s+11,v[s+11]|2))),
 ('zero-size',rec(mutate(mutate(v,s+4,0),s+5,v[s+5]&0x0f))),('invalid-frame-rate',rec(mutate(v,s+7,v[s+7]&0xf0))),
 ('extension-id',rec(mutate(v,e+4,0xf0|v[e+4]&15))),('interlaced-sequence',rec(mutate(v,e+5,v[e+5]&~8))),
 ('gop-marker',rec(mutate(v,g+5,v[g+5]&~0x08))),('picture-type',rec(mutate(v,p0+5,v[p0+5]&~0x38))),
 ('no-picture-extension',rec(v[:pe]+v[slice0:])),('missing-first-slice',rec(v[:slice0]+v[v.index(b'\0\0\1\x02',slice0):])),
 ('bad-quantiser',rec(mutate(v,slice0+4,v[slice0+4]&7))),('unknown-code',rec(v+b'\0\0\1\xb4\xff')),
 ('early-eos',rec(v[:slice0]+b'\0\0\1\xb7')),('post-eos-data',rec(v+b'\0\0\1\xb7x')),
 ('duplicate-pic',rec(v+last[1])),('truncated-extension',rec(v[:e+6])),
 ('geometry-switch',rec(v)+rec(mutate(v,s+4,v[s+4]^1))) ]:
  q=subprocess.run([a.candidate,'trace-mpeg2-85'],input=wire,capture_output=True,timeout=15)
  assert q.returncode and not q.stdout,label
  reject.append(label)
print(json.dumps(dict(profile='MPEG2 Main progressive 4:2:0 header field trace: sequence/extension, GOP, I/P/B picture and picture coding extension, row-slice prefixes, sequence end; no macroblock/entropy, optional matrix, unsupported extension, interlaced, nonrow slice, or global log formatting claim. Exact packet identity + bit offset/length/name/value vs FFmpeg9.1.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
