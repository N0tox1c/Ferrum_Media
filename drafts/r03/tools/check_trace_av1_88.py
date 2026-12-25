"""FFmpeg9.1 trace_headers structured AV1 header subset vs independent
local synthetic-only libaom-av1 source generator, pinned by SHA."""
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
gen='/usr/bin/ffmpeg';gen_sha=sha(Path(gen).read_bytes());gen_version=run([gen,'-version'])[0].splitlines()[0].decode()
cases=[];reject=[]
packet=re.compile(rb'\[trace_headers @ [^\]]+\] Packet: (\d+) bytes')
field=re.compile(rb'\[trace_headers @ [^\]]+\] (\d+)\s+([^\s]+)\s+([01]+) = (-?\d+)\s*$')
header={b'obu_forbidden_bit',b'obu_type',b'obu_extension_flag',b'obu_has_size_field',b'obu_reserved_1bit',b'obu_size'}
frame_names={b'show_existing_frame',b'frame_type',b'show_frame',b'error_resilient_mode',b'disable_cdf_update',b'allow_screen_content_tools',b'force_integer_mv',b'frame_size_override_flag',b'order_hint'}
section={b'OBU header',b'Sequence Header',b'Frame Header',b'Temporal Delimiter',b'Tile Group',b'Tile Header'}
def rec(b):return struct.pack('<I',len(b))+b
def compare(label,wire):
 raw,logs=run([a.ffmpeg,'-hide_banner','-nostdin','-loglevel','info','-f','obu','-i','pipe:0','-map','0:0','-c','copy','-bsf','trace_headers','-f','data','pipe:1'],wire)
 assert raw==wire,label
 p=json.loads(run([a.ffprobe,'-v','error','-f','obu','-show_packets','-show_entries','packet=size,pos,data_hash','-show_data_hash','SHA256','-of','json','pipe:0'],wire)[0])
 groups=[];sizes=[];current=None
 for line in logs.splitlines():
  m=packet.search(line)
  if m:sizes.append(int(m[1]));groups.append([]);current=None;continue
  if b'] ' not in line:continue
  title=line.split(b'] ',1)[1]
  if title in section:current=title;continue
  m=field.search(line)
  if m and groups:
   offset,name,bits,value=m.groups()
   if current==b'Frame Header' and name not in frame_names:continue
   if current in (b'Tile Group',b'Tile Header',b'Temporal Delimiter'):continue
   assert current in section,(label,current,line)
   groups[-1].append(b'%d %d %s %d\n'%(int(offset),len(bits),name,int(value)))
 assert len(groups)==len(p['packets'])==len(sizes)
 at=0;inp=b'';want=b'';packets=[]
 for row,n,fields in zip(p['packets'],sizes,groups):
  v=wire[at:at+n];assert len(v)==n and int(row['size'])==n and int(row['pos'])==at and row['data_hash']=='SHA256:'+sha(v),(label,row,n)
  assert len(fields)>0;diag=b''.join(fields);inp+=rec(v);want+=rec(diag)+rec(v);packets.append(v);at+=n
 assert at==len(wire)
 got=run([a.candidate,'trace-av1-88'],inp)[0]
 if got!=want:
  # First mismatch is printed as field text for actionable differential QA.
  def reports(b):
   out=[]
   while b:
    n=int.from_bytes(b[:4],'little');out.append(b[4:4+n].splitlines());b=b[4+n:];n=int.from_bytes(b[:4],'little');b=b[4+n:]
   return out
  for i,(r,s) in enumerate(zip(reports(got),reports(want))):
   if r!=s:
    import difflib;raise AssertionError((label,i,'\n'.join(difflib.unified_diff([x.decode() for x in r],[x.decode() for x in s]))))
  raise AssertionError((label,len(got),len(want)))
 cases.append([label,len(groups),sum(map(len,groups)),sha(got)])
 return packets
last=None
for pix in ('yuv420p','yuv420p10le'):
 for w,h,r in ((32,32,24),(64,48,25),(82,50,30),(160,96,60)):
  for still in (0,1):
   cmd=[gen,'-v','error','-f','lavfi','-i',f'testsrc2=s={w}x{h}:r={r}','-frames:v','1' if still else '8','-c:v','libaom-av1','-pix_fmt',pix,'-cpu-used','8','-lag-in-frames','0','-g','4','-still-picture',str(still),'-f','obu','pipe:1']
   wire=run(cmd)[0];packets=compare(f'{pix}-{w}x{h}-{r}-still{still}',wire)
   if not still:last=packets
   wire=run(cmd[:-3]+['-color_range','tv','-colorspace','bt709','-color_primaries','bt709','-color_trc','bt709']+cmd[-3:])[0]
   compare(f'{pix}-{w}x{h}-{r}-still{still}-color',wire)
v=last[0]
def obus(b):
 at=0;out=[]
 while at<len(b):
  start=at;t=(b[at]>>3)&15;at+=1;n=0;shift=0
  while True:
   x=b[at];at+=1;n|=(x&127)<<shift;shift+=7
   if x<128:break
  out.append((start,at,t,at+n));at+=n
 return out
ns=obus(v);find=lambda typ:next((start,h,end) for start,h,t,end in ns if t==typ)
sa,sh,se=find(1);ia,ih,ie=find(6);ta,th,te=find(2)
mut=lambda b,i,v:b[:i]+bytes([v])+b[i+1:]
for label,wire in [
 ('empty',b''),('truncated-record',rec(v)[:-1]),('forbidden-bit',rec(mut(v,sa,v[sa]|128))),('extension-flag',rec(mut(v,sa,v[sa]|4))),
 ('no-size-field',rec(mut(v,sa,v[sa]&~2))),('reserved-bit',rec(mut(v,sa,v[sa]|1))),('missing-sequence',rec(v[:sa]+v[se:])),
 ('missing-delimiter',rec(v[te:])),('missing-frame',rec(v[:ia])),('nonkey-first',rec(last[1])),('unsupported-profile',rec(mut(v,sh,v[sh]|0x20))),
 ('show-existing',rec(mut(v,ih,v[ih]|128))),('hidden-frame',rec(mut(v,ih,v[ih]&~0x10))),('unsupported-frame-type',rec(mut(v,ih,v[ih]|0x40))),
 ('duplicate-delimiter',rec(v[:te]+v[ta:te]+v[te:])),('duplicate-frame',rec(v+v[ia:ie])),('noncanonical-size',rec(v[:sa+1]+bytes([v[sa+1]|128,0])+v[sa+2:])),
 ('truncated-size',rec(v[:sa+1]+b'\x80')),('truncated-sequence',rec(v[:sh+2])) ]:
  q=subprocess.run([a.candidate,'trace-av1-88'],input=wire,capture_output=True,timeout=15);assert q.returncode and not q.stdout,label;reject.append(label)
print(json.dumps(dict(profile='AV1 low overhead sized base-layer OBU headers and Main profile 8/10bit420 sequence syntax, still/regular single operating point without timing model/frame IDs/film grain; one visible key/inter frame prefix through order_hint, opaque remaining frame/tile entropy. Exact structured fields vs pinned FFmpeg9.1; no full frame syntax/log formatting claim.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,generator_sha=gen_sha,generator_version=gen_version,cases=cases,reject=reject)))
