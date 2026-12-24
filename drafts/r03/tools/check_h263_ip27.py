"""Decode genuine H.263 I/P sequences against pinned FFmpeg."""
import argparse,hashlib,pathlib,subprocess,struct,json
p=argparse.ArgumentParser()
for v in ('candidate','ffmpeg','ffprobe','fixture-generator'):
 p.add_argument('--'+v,required=True);p.add_argument('--'+v+'-sha',required=True)
a=p.parse_args()
for v in ('candidate','ffmpeg','ffprobe','fixture_generator'):
 assert hashlib.sha256(pathlib.Path(getattr(a,v)).read_bytes()).hexdigest()==getattr(a,v+'_sha')
def run(c,b=b''):return subprocess.run(c,input=b,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True).stdout
cases=[];rejected=[]
for w,h in [(128,96),(176,144),(352,288)]:
 for source in ['testsrc2','smptebars']:
  es=run([a.fixture_generator,'-v','error','-f','lavfi','-i',f'{source}=size={w}x{h}:rate=25','-frames:v','8','-c:v','h263','-g','4','-q:v','5','-threads','1','-f','h263','-'])
  packets=json.loads(run([a.ffprobe,'-v','error','-f','h263','-show_packets','-show_entries','packet=pos,size,flags','-of','json','-'],es))['packets']
  assert len(packets)==8 and sum(not (es[int(p['pos'])+4]&2) for p in packets)==2
  def record(i,p):return struct.pack('<qI',i,int(p['size']))+es[int(p['pos']):int(p['pos'])+int(p['size'])]
  data=b''.join(record(i-5,p) for i,p in enumerate(packets))
  cmd=[a.candidate,'h263-ip-decode',str(w),str(h)]
  got=run(cmd,data);ref=run([a.ffmpeg,'-v','error','-f','h263','-i','-','-pix_fmt','yuv420p','-f','rawvideo','-'],es)
  assert len(got)==len(ref)==8*w*h*3//2
  peak=max(abs(i-j) for i,j in zip(got,ref));assert peak<=2,(source,w,peak)
  cases.append(dict(source=source,width=w,height=h,frames=8,bytes=len(got),peak=peak))
  for label,b in [('orphan',record(0,packets[1])),('clockgap',record(0,packets[0])+record(2,packets[1])),('merged',struct.pack('<qI',0,len(es))+es),('truncated',data[:-1])]:
   r=subprocess.run(cmd,input=b,capture_output=True);assert r.returncode and not r.stdout;rejected.append([source,w,label])
print(json.dumps(dict(cases=cases,rejected=rejected,candidate_sha256=a.candidate_sha)))
