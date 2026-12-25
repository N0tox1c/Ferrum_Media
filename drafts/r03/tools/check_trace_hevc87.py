"""FFmpeg9.1 trace_headers structured HEVC header subset vs independent
local synthetic-only libx265 source generator, pinned by SHA."""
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
header={b'forbidden_zero_bit',b'nal_unit_type',b'nuh_layer_id',b'nuh_temporal_id_plus1'}
slice_names=header|{b'first_slice_segment_in_pic_flag',b'no_output_of_prior_pics_flag',b'slice_pic_parameter_set_id',b'slice_type',b'pic_output_flag',b'slice_pic_order_cnt_lsb'}
section={b'Access Unit Delimiter',b'Video Parameter Set',b'Sequence Parameter Set',b'Picture Parameter Set',b'Prefix Supplemental Enhancement Information',b'Supplemental Enhancement Information',b'Slice Segment Header'}
ptl_names={b'general_profile_space',b'general_tier_flag',b'general_profile_idc',b'general_progressive_source_flag',b'general_interlaced_source_flag',b'general_non_packed_constraint_flag',b'general_frame_only_constraint_flag',b'general_level_idc'}
def rec(b):return struct.pack('<I',len(b))+b
def compare(label,wire):
 raw,logs=run([a.ffmpeg,'-hide_banner','-nostdin','-loglevel','info','-f','hevc','-i','pipe:0','-map','0:0','-c','copy','-bsf','trace_headers','-f','data','pipe:1'],wire)
 assert raw==wire,label
 p=json.loads(run([a.ffprobe,'-v','error','-f','hevc','-show_packets','-show_entries','packet=size,pos,data_hash','-show_data_hash','SHA256','-of','json','pipe:0'],wire)[0])
 groups=[];sizes=[];current=None;after_vui=False
 for line in logs.splitlines():
  m=packet.search(line)
  if m:sizes.append(int(m[1]));groups.append([]);current=None;continue
  if b'] ' not in line:continue
  title=line.split(b'] ',1)[1]
  if title in section:current=title;after_vui=False;continue
  m=field.search(line)
  if m and groups:
   offset,name,bits,value=m.groups()
   if current in (b'Supplemental Enhancement Information',b'Prefix Supplemental Enhancement Information') and name not in header:continue
   if current==b'Slice Segment Header' and name not in slice_names:continue
   if current in (b'Video Parameter Set',b'Sequence Parameter Set') and name.startswith(b'general_') and name not in ptl_names and not name.startswith(b'general_profile_compatibility_flag['):continue
   if current==b'Sequence Parameter Set':
    if after_vui:continue
    if name==b'vui_parameters_present_flag':after_vui=True
   assert current in section,(label,current,line)
   groups[-1].append(b'%d %d %s %d\n'%(int(offset),len(bits),name,int(value)))
 assert len(groups)==len(p['packets'])==len(sizes)
 at=0;inp=b'';want=b'';packets=[]
 for row,n,fields in zip(p['packets'],sizes,groups):
  v=wire[at:at+n];assert len(v)==n and int(row['size'])==n and int(row['pos'])==at and row['data_hash']=='SHA256:'+sha(v),(label,row,n)
  assert len(fields)>0;diag=b''.join(fields);inp+=rec(v);want+=rec(diag)+rec(v);packets.append(v);at+=n
 assert at==len(wire)
 got=run([a.candidate,'trace-hevc-87'],inp)[0]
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
for profile,pix in (('main','yuv420p'),('main10','yuv420p10le')):
 for bf in (0,2):
  for w,h,r in ((32,32,24),(64,48,25),(82,50,30),(160,96,60)):
   cfg=f'pools=none:frame-threads=1:wpp=0:repeat-headers=1:aud=1:bframes={bf}:b-pyramid=0:open-gop=0:keyint=6:min-keyint=6:scenecut=0:log-level=error'
   cmd=[gen,'-v','error','-f','lavfi','-i',f'testsrc2=s={w}x{h}:r={r}','-frames:v','12','-c:v','libx265','-profile:v',profile,'-pix_fmt',pix,'-x265-params',cfg,'-f','hevc','pipe:1']
   wire=run(cmd)[0];last=compare(f'{profile}-b{bf}-{w}x{h}-{r}',wire)
v=last[0]
def nals(b):
 matches=list(re.finditer(rb'\x00\x00(?:\x00)?\x01',b));return [(m.start(),m.end(),(b[m.end()]>>1)&63,matches[i+1].start() if i+1<len(matches) else len(b)) for i,m in enumerate(matches)]
ns=nals(v);find=lambda typ:next((start,h,end) for start,h,t,end in ns if t==typ)
va,vh,ve=find(32);sa,sh,se=find(33);pa,ph,pe=find(34);ia,ih,ie=next((x,y,z) for x,y,t,z in ns if t in (19,20));aa,ah,ae=find(35)
mut=lambda b,i,v:b[:i]+bytes([v])+b[i+1:]
for label,wire in [
 ('empty',b''),('truncated-record',rec(v)[:-1]),('bad-prefix',rec(mut(v,0,9))),('non-IDR-first',rec(last[1])),
 ('forbidden-nal-bit',rec(mut(v,sh,v[sh]|128))),('layer-id',rec(mut(v,sh+1,v[sh+1]|8))),('temporal-id',rec(mut(v,sh+1,v[sh+1]^3))),
 ('missing-vps',rec(v[:va]+v[ve:])),('missing-sps',rec(v[:sa]+v[se:])),('missing-pps',rec(v[:pa]+v[pe:])),
 ('wrong-slice-nal',rec(mut(v,ih,2<<1))),('truncated-sps',rec(v[:sh+4]+v[se:])),
 ('invalid-epb',rec(v[:sh+4]+b'\0\0\3\4'+v[sh+4:])),('duplicate-aud',rec(v[:ae]+v[aa:ae]+v[ae:])),
 ('duplicate-slice',rec(v+v[ia:ie])),('no-slice',rec(v[:ia])),('first-slice-flag',rec(mut(v,ih+2,v[ih+2]&127))) ]:
  q=subprocess.run([a.candidate,'trace-hevc-87'],input=wire,capture_output=True,timeout=15);assert q.returncode and not q.stdout,label;reject.append(label)
print(json.dumps(dict(profile='HEVC Annex-B Main/Main10 progressive 4:2:0 single layer/sublayer, stable in-band VPS/SPS/PPS one IDR/TRAIL slice; bounded nonextension VPS/PPS, SPS prefix through VUI flag, PTL selected fields and reorder/geometry/depth, AUD and slice prefix through POC. Remaining SPS VUI and VCL/SEI payload not traced; no full syntax/entropy/global formatting claim.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,generator_sha=gen_sha,generator_version=gen_version,cases=cases,reject=reject)))
