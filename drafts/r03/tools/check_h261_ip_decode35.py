"""Decode genuine H.261 I/P sequences against pinned FFmpeg."""
import argparse,hashlib,pathlib,subprocess,struct,json
p=argparse.ArgumentParser()
for v in ('candidate','ffmpeg','ffprobe','fixture-generator'):
 p.add_argument('--'+v,required=True);p.add_argument('--'+v+'-sha',required=True)
a=p.parse_args()
for v in ('candidate','ffmpeg','ffprobe','fixture_generator'):
 assert hashlib.sha256(pathlib.Path(getattr(a,v)).read_bytes()).hexdigest()==getattr(a,v+'_sha')
def run(c,b=b''):return subprocess.run(c,input=b,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True).stdout
cases=[];rejected=[]
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
for w,h in [(176,144),(352,288)]:
 for source in ['testsrc2','smptebars']:
  es=run([a.fixture_generator,'-v','error','-f','lavfi','-i',f'{source}=size={w}x{h}:rate=30000/1001','-frames:v','8','-c:v','h261','-g','4','-q:v','5','-threads','1','-f','h261','-'])
  packets=json.loads(run([a.ffprobe,'-v','error','-f','h261','-show_packets','-show_entries','packet=pos,size,flags','-of','json','-'],es))['packets']
  assert len(packets)==8 and sum(bool(es[int(p['pos'])+3]&16) for p in packets)==2
  types=json.loads(run([a.ffprobe,'-v','error','-f','h261','-show_frames','-show_entries','frame=pict_type,key_frame','-of','json','-'],es))['frames'];assert [v['pict_type'] for v in types]==['I','P','P','P']*2
  def record(i,p):return struct.pack('<qI',i,int(p['size']))+es[int(p['pos']):int(p['pos'])+int(p['size'])]
  data=b''.join(record(i-5,p) for i,p in enumerate(packets))
  cmd=[a.candidate,'h261-ip-decode35',str(w),str(h)]
  got=run(cmd,data);ref=run([a.ffmpeg,'-v','error','-f','h261','-i','-','-pix_fmt','yuv420p','-fps_mode','passthrough','-f','rawvideo','-'],es)
  assert len(got)==len(ref)==8*w*h*3//2
  peak=max(abs(i-j) for i,j in zip(got,ref));assert peak<=2,(source,w,peak)
  restarted=run(cmd,b"".join(record(i,p) for i,p in enumerate(packets[4:])))
  assert restarted==got[4*w*h*3//2:]
  cases.append(dict(source=source,width=w,height=h,frames=8,bytes=len(got),peak=peak,closed_gop_restart=True))
  for label,b in [('orphan',record(0,packets[1])),('clockgap',record(0,packets[0])+record(2,packets[1])),('merged',struct.pack('<qI',0,len(es))+es),('truncated',data[:-1]),('forged-key',record(0,packets[1])[:15]+bytes([record(0,packets[1])[15]|16])+record(0,packets[1])[16:]),('bad-tr',record(0,packets[0])+record(1,packets[2]))]:
   r=subprocess.run(cmd,input=b,capture_output=True);assert r.returncode and not r.stdout;rejected.append([source,w,label])
print(json.dumps(dict(cases=cases,rejected=rejected,candidate_sha256=a.candidate_sha)))
