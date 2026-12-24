"""Abbreviated AVI1 MJPEG to self-contained JPEG vs FFmpeg 9.1 BSF."""
import argparse, hashlib, json, struct, subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):
 p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:
 assert sha(Path(v).read_bytes())==h
def run(argv,b=b''):return subprocess.check_output(argv,input=b)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
cases=[];reject=[]
from tempfile import TemporaryDirectory
with TemporaryDirectory() as d:
 d=Path(d)
 for i,lines in enumerate([['Hello, World','Two lines\nSecond'],['Unicode Ω','Привет, 雪'],['One','Two, three, four']]):
  inp=d/'x.srt';orig=d/'orig.mkv';cross=d/'cross.mkv'
  inp.write_text(f'1\n00:00:01,010 --> 00:00:02,020\n{lines[0]}\n\n2\n00:00:03,000 --> 00:00:04,000\n{lines[1]}\n\n',encoding='utf-8')
  run([a.ffmpeg,'-v','error','-y','-i',str(inp),'-c:s','ass',str(orig)])
  run([a.ffmpeg,'-v','error','-y','-i',str(orig),'-c:s','ass',str(cross)])
  def frames(p):
   packets=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_data_hash','sha256','-of','json',str(p)]))['packets'];out=[];data=p.read_bytes()
   for q in packets:
    pos=int(q['pos']);size=int(q['size']);h=q['data_hash'].split(':')[1];found=[]
    for offset in range(pos,min(pos+16,len(data)-size+1)):
     b=data[offset:offset+size]
     if sha(b)==h: found.append(b)
    assert len(found)==1
    out.append((int(q['pts']),int(q['duration']),found[0]))
   return out
  first=frames(orig);second=frames(cross);assert first==second and len(first)==2
  for j,(pts,dur,x) in enumerate(first):
   assert x==f'{j},0,Default,,0,0,0,,'.encode()+lines[j].replace('\n','\\N').encode()
   actual=run([a.candidate,'subtitle-decode','ass',str(pts),str(dur)],x);assert actual==x
   encoded=run([a.candidate,'subtitle-encode','ass',str(pts),str(dur)],actual);assert encoded==second[j][2]
   cases.append([i,j,pts,dur,sha(encoded)])
for k,raw,pts,dur in [('empty',b'',0,1),('style',b'0,0,Other,,0,0,0,,x',0,1),('override',b'0,0,Default,,0,0,0,,{\\an8}x',0,1),('readorder',b'-1,0,Default,,0,0,0,,x',0,1),('line',b'0,0,Default,,0,0,0,,x\nfoo',0,1),('margin',b'0,0,Default,,1,0,0,,x',0,1),('utf8',b'0,0,Default,,0,0,0,,\xff',0,1),('duration',b'0,0,Default,,0,0,0,,x',0,0)]:
 for op in ('subtitle-encode','subtitle-decode'):
  r=subprocess.run([a.candidate,op,'ass',str(pts),str(dur)],input=raw,capture_output=True);assert r.returncode and not r.stdout,k
  reject.append([k,op])
print(json.dumps(dict(profile='canonical default ASS v4+ event, readorder retained as TextFormat::Ass; no rendering',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
