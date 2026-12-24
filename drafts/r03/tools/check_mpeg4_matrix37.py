#!/usr/bin/env python3
"""Real FFmpeg9.1 MPEG4 ASP I/P/B differential: coded DTS -> display PTS."""
import argparse,hashlib,json,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
def run(c,b=b'',ok=True):
 r=subprocess.run(list(map(str,c)),input=b,capture_output=True,timeout=240)
 if ok:assert r.returncode==0,(c,r.stderr.decode(errors='replace'))
 else:assert r.returncode>0 and not r.stdout,(c,r.returncode)
 return r.stdout
for b,n in ((a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')):assert run([b,'-version']).startswith((n+' version 9.1 ').encode())
def generate(w,h,n,bf,g,source,extra=('-mpeg_quant','1')):
 return run([a.ffmpeg,'-v','error','-f','lavfi','-i',f'{source}=size={w}x{h}:rate=25','-frames:v',n,'-c:v','mpeg4','-bf',bf,'-g',g,'-q:v','5','-threads','1',*extra,'-f','m4v','-'])
def get_packets(es):
 p=json.loads(run([a.ffprobe,'-v','error','-f','m4v','-show_packets','-show_entries','packet=pts,dts,duration,size,pos,flags','-of','json','-'],es))['packets']
 result=[]
 for q in p:
  d=q['duration'];assert d>0 and q['pts']%d==q['dts']%d==0
  b=es[int(q['pos']):int(q['pos'])+int(q['size'])]
  at=b.index(b'\x00\x00\x01\xb6');kind=b[at+4]>>6
  assert (kind==0)==('K' in q['flags'])
  result.append((q['pts']//d-5,q['dts']//d-5,b,kind))
 return result
def record(q):
 pts,dts,b,_=q
 return struct.pack('<qqI',pts,dts,len(b))+b
def records(q):return b''.join(map(record,q))
cases=[];rejected=[]
for w,h,n,bf,g,source in [(32,32,3,1,100,'testsrc2'),(64,48,9,1,8,'smptebars'),(128,96,29,1,8,'testsrc2'),(128,96,29,2,8,'testsrc2'),(256,240,9,2,100,'testsrc2'),(256,240,9,1,8,'smptebars')]:
 es=generate(w,h,n,bf,g,source);packets=get_packets(es)
 stream=json.loads(run([a.ffprobe,"-v","error","-f","m4v","-show_streams","-of","json","-"],es))["streams"][0];assert str(stream["quarter_sample"]).lower()=="false"
 assert len(packets)==n and sorted(q[0] for q in packets)==list(range(-5,n-5)) and [q[1] for q in packets]==list(range(-6,n-6))
 assert any(q[3]==2 for q in packets) and [q[0] for q in packets]!=sorted(q[0] for q in packets)
 ref=run([a.ffmpeg,'-v','error','-xerror','-f','m4v','-i','-','-pix_fmt','yuv420p','-f','rawvideo','-'],es)
 got=run([a.candidate,'mpeg4-matrix-ipb-decode',w,h],records(packets))
 assert len(ref)==len(got)==n*w*h*3//2
 delta=max(abs(x-y)for x,y in zip(got,ref));assert delta<=3,(w,h,n,bf,source,delta)
 cases.append(dict(shape=[w,h],source=source,frames=n,bframes=sum(q[3]==2 for q in packets),anchors=sum(q[3]!=2 for q in packets),gop=g,max_b=bf,bytes=len(got),peak=delta,coded_sha256=sha(es),decoded_sha256=sha(got)))
# Genuine 2-B example supplies malformed reorder and independently bad DTS/PTS.
w,h=128,96;es=generate(w,h,9,2,100,'testsrc2');q=get_packets(es);assert [x[3]for x in q[:4]]==[0,1,2,2]
cmd=[a.candidate,'mpeg4-matrix-ipb-decode',w,h]
for label,b,c in [
 ('orphan-B',record(q[2]),cmd),
 ('missing-B-drain',records(q[:2]),cmd),
 ('DTS-gap',record(q[0])+record((q[1][0],q[1][1]+1,q[1][2],q[1][3])),cmd),
 ('bitstream-PTS-mismatch',record(q[0])+record((q[1][0]-1,q[1][1],q[1][2],q[1][3])),cmd),
 ('duplicate-PTS',records(q[:2])+record((q[1][0],q[2][1],q[2][2],q[2][3])),cmd),
 ('B-out-of-order',records(q[:2])+record((q[3][0],q[2][1],q[3][2],q[3][3])),cmd),
 ('packed-VOP',record((q[0][0],q[0][1],q[0][2]+q[1][2],0)),cmd),
 ('truncated-record',records(q)[:-1],cmd),
 ('wrong-shape',records(q),[a.candidate,'mpeg4-matrix-ipb-decode',64,48]),
 ('simple-profile',records(get_packets(generate(w,h,3,0,100,'testsrc2',()))),cmd),
 ('custom-matrix',records(get_packets(generate(w,h,5,1,100,'testsrc2',('-mpeg_quant','1','-intra_matrix',','.join(['16']*64))))),cmd),
 ('qpel-matrix',records(get_packets(generate(w,h,5,1,100,'testsrc2',('-mpeg_quant','1','-flags','+qpel')))),cmd),
 ('half-pel-profile',records(get_packets(generate(w,h,5,1,100,'testsrc2',()))),cmd),
 ('wrong-provider',records(q),[a.candidate,'mpeg4-ipb-decode',w,h]),
]:
 run(c,b,False);rejected.append(label)
print(json.dumps(dict(profile='MPEG4 ASP 420 progressive matrix quant I/P/B, 25Hz and two B max',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases,rejected=rejected)))
