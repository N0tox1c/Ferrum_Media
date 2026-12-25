"""FFmpeg9.1 trace_headers structured H264 header subset vs independent
local synthetic-only libx264 source generator, pinned by SHA."""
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
header={b'forbidden_zero_bit',b'nal_ref_idc',b'nal_unit_type'}
slice_names=header|{b'first_mb_in_slice',b'slice_type',b'pic_parameter_set_id',b'frame_num',b'idr_pic_id',b'pic_order_cnt_lsb',b'delta_pic_order_cnt_bottom'}
section={b'Access Unit Delimiter',b'Sequence Parameter Set',b'Picture Parameter Set',b'Supplemental Enhancement Information',b'Slice Header'}
def rec(b):return struct.pack('<I',len(b))+b
def compare(label,wire):
 raw,logs=run([a.ffmpeg,'-hide_banner','-nostdin','-loglevel','info','-f','h264','-i','pipe:0','-map','0:0','-c','copy','-bsf','trace_headers','-f','data','pipe:1'],wire)
 assert raw==wire,label
 p=json.loads(run([a.ffprobe,'-v','error','-f','h264','-show_packets','-show_entries','packet=size,pos,data_hash','-show_data_hash','SHA256','-of','json','pipe:0'],wire)[0])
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
   if current==b'Supplemental Enhancement Information' and name not in header:continue
   if current==b'Slice Header' and name not in slice_names:continue
   assert current in section,(label,current,line)
   groups[-1].append(b'%d %d %s %d\n'%(int(offset),len(bits),name,int(value)))
 assert len(groups)==len(p['packets'])==len(sizes)
 at=0;inp=b'';want=b'';packets=[]
 for row,n,fields in zip(p['packets'],sizes,groups):
  v=wire[at:at+n];assert len(v)==n and int(row['size'])==n and int(row['pos'])==at and row['data_hash']=='SHA256:'+sha(v),(label,row,n)
  assert len(fields)>0;diag=b''.join(fields);inp+=rec(v);want+=rec(diag)+rec(v);packets.append(v);at+=n
 assert at==len(wire)
 got=run([a.candidate,'trace-avc-86'],inp)[0]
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
for profile,bf in (('baseline',0),('main',0),('main',2),('high',0),('high',2)):
 for w,h,r in ((32,32,24),(64,48,25),(82,50,30),(160,96,60)):
  cfg=f'aud=1:repeat-headers=1:slices=1:keyint=6:min-keyint=6:scenecut=0:bframes={bf}:threads=1:ref=2'
  cmd=[gen,'-v','error','-f','lavfi','-i',f'testsrc2=s={w}x{h}:r={r}','-frames:v','12','-c:v','libx264','-profile:v',profile,'-pix_fmt','yuv420p','-x264-params',cfg,'-f','h264','pipe:1']
  wire=run(cmd)[0];last=compare(f'{profile}-b{bf}-{w}x{h}-{r}',wire)
  # explicit VUI color and non-square SAR; separate stream configuration.
  wire=run(cmd[:-3]+['-vf','setsar=4/3','-color_range','tv','-colorspace','bt709','-color_primaries','bt709','-color_trc','bt709']+cmd[-3:])[0]
  compare(f'{profile}-b{bf}-{w}x{h}-{r}-vui',wire)
v=last[0]
def nals(b):
 matches=list(re.finditer(rb'\x00\x00(?:\x00)?\x01',b));return [(m.start(),m.end(),b[m.end()]&31,matches[i+1].start() if i+1<len(matches) else len(b)) for i,m in enumerate(matches)]
ns=nals(v);find=lambda typ:next((start,h,end) for start,h,t,end in ns if t==typ)
sa,sh,se=find(7);pa,ph,pe=find(8);ia,ih,ie=find(5);aa,ah,ae=find(9)
mut=lambda b,i,v:b[:i]+bytes([v])+b[i+1:]
for label,wire in [
 ('empty',b''),('truncated-record',rec(v)[:-1]),('bad-prefix',rec(mut(v,0,9))),('non-IDR-first',rec(last[1])),
 ('forbidden-nal-bit',rec(mut(v,sh,v[sh]|128))),('unsupported-profile',rec(mut(v,sh+1,110))),
 ('reserved-constraint-bits',rec(mut(v,sh+2,v[sh+2]|1))),('missing-sps',rec(v[:sa]+v[se:])),('missing-pps',rec(v[:pa]+v[pe:])),
 ('wrong-slice-nal',rec(mut(v,ih,(v[ih]&0xe0)|2))),('truncated-sps',rec(v[:sh+3]+v[se:])),
 ('invalid-epb',rec(v[:sh+4]+b'\0\0\3\4'+v[sh+4:])),('AUD-ref-idc',rec(mut(v,ah,v[ah]|0x20))),
 ('duplicate-aud',rec(v[:ae]+v[aa:ae]+v[ae:])),('duplicate-slice',rec(v+v[ia:ie])),
 ('no-slice',rec(v[:ia])),('midstream-sps-change',rec(v)+rec(mut(v,sh+3,v[sh+3]+1))) ]:
  q=subprocess.run([a.candidate,'trace-avc-86'],input=wire,capture_output=True,timeout=15);assert q.returncode and not q.stdout,label;reject.append(label)
print(json.dumps(dict(profile='H264 Annex-B Baseline/Main/High progressive 8bit420, one stable in-band SPS/PPS and slice per packet, exact SPS/PPS/AUD non-HRD/non-scaling syntax, NAL header and slice prefix through frame_num/idrp_id/POC, opaque remaining VCL/SEI; no global formatting or full syntax/entropy claim. Exact fields vs pinned FFmpeg9.1.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,generator_sha=gen_sha,generator_version=gen_version,cases=cases,reject=reject)))
