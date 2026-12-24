"""Decode genuine MPEG4 Part2 I/P sequences against pinned FFmpeg."""
import argparse,hashlib,pathlib,subprocess,struct,json
p=argparse.ArgumentParser()
for v in ('candidate','ffmpeg','ffprobe','fixture-generator'):
 p.add_argument('--'+v,required=True);p.add_argument('--'+v+'-sha',required=True)
a=p.parse_args()
for v in ('candidate','ffmpeg','ffprobe','fixture_generator'):
 assert hashlib.sha256(pathlib.Path(getattr(a,v)).read_bytes()).hexdigest()==getattr(a,v+'_sha')
def run(c,b=b''):
 r=subprocess.run(c,input=b,capture_output=True)
 if r.returncode:raise RuntimeError((c,r.stderr.decode(errors='replace')))
 return r.stdout
cases=[];rejected=[]
for w,h in [(64,48),(128,96),(256,240)]:
 for source in ['testsrc2','smptebars']:
  es=run([a.fixture_generator,'-v','error','-f','lavfi','-i',f'{source}=size={w}x{h}:rate=25','-frames:v','8','-c:v','mpeg4','-g','4','-bf','0','-q:v','5','-threads','1','-f','m4v','-'])
  packets=json.loads(run([a.ffprobe,'-v','error','-f','m4v','-show_packets','-show_entries','packet=pos,size,flags','-of','json','-'],es))['packets']
  assert len(packets)==8 and sum('K' in p['flags'] for p in packets)==2
  def record(i,p):return struct.pack('<qI',i,int(p['size']))+es[int(p['pos']):int(p['pos'])+int(p['size'])]
  data=b''.join(record(i-5,p) for i,p in enumerate(packets))
  cmd=[a.candidate,'mpeg4-ip-decode',str(w),str(h)]
  got=run(cmd,data);ref=run([a.ffmpeg,'-v','error','-f','m4v','-i','-','-pix_fmt','yuv420p','-f','rawvideo','-'],es)
  assert len(got)==len(ref)==8*w*h*3//2
  peak=max(abs(i-j) for i,j in zip(got,ref));assert peak<=2,(source,w,peak)
  cases.append(dict(source=source,width=w,height=h,frames=8,bytes=len(got),peak=peak))
  for label,b in [('orphan',record(0,packets[1])),('clockgap',record(0,packets[0])+record(2,packets[1])),('bitstream-clockgap',record(0,packets[0])+record(1,packets[2])),('merged',struct.pack('<qI',0,len(es))+es),('truncated',data[:-1])]:
   r=subprocess.run(cmd,input=b,capture_output=True);assert r.returncode and not r.stdout;rejected.append([source,w,label])
# Genuine Advanced Simple / B picture stream must not silently decode.
bframes=run([a.fixture_generator,'-v','error','-f','lavfi','-i','testsrc2=size=128x96:rate=25','-frames:v','8','-c:v','mpeg4','-g','4','-bf','1','-q:v','5','-threads','1','-f','m4v','-'])
bp=json.loads(run([a.ffprobe,'-v','error','-f','m4v','-show_packets','-show_entries','packet=pos,size','-of','json','-'],bframes))['packets']
br=b''.join(struct.pack('<qI',i,int(p['size']))+bframes[int(p['pos']):int(p['pos'])+int(p['size'])] for i,p in enumerate(bp))
r=subprocess.run([a.candidate,'mpeg4-ip-decode','128','96'],input=br,capture_output=True)
assert r.returncode and not r.stdout;rejected.append(['testsrc2',128,'B-profile'])
print(json.dumps(dict(cases=cases,rejected=rejected,candidate_sha256=a.candidate_sha)))
