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
import zlib
with TemporaryDirectory() as d:
 d=Path(d)
 for i,words in enumerate(["Hello, World","Two lines\nSecond","Unicode Ω","Привет, 雪","One & Two","Quote: \"A\" and apostrophe'","A, B, C"]):
  pts=1010+i*100;dur=1010
  def time(n):return f'00:00:{n//1000:02},{n%1000:03}'
  inp=d/'x.srt';inp.write_text(f'1\n{time(pts)} --> {time(pts+dur)}\n{words}\n\n',encoding='utf-8')
  args=[a.ffmpeg,'-v','error','-i',str(inp),'-map','0:s','-c:s','ttml']
  expected=run(args+['-f','data','-'])
  actual=run([a.candidate,'subtitle-encode','ttml',str(pts),str(dur)],words.encode())
  assert actual==expected and actual.startswith(b'<span region="Default">') and actual.endswith(b'</span>')
  frame=run(args+['-f','framecrc','-']).decode();line=[x for x in frame.splitlines() if not x.startswith('#')];assert len(line)==1 and '#tb 0: 1/1000000' in frame
  fields=[x.strip() for x in line[0].split(',')]
  assert list(map(int,fields[:5]))==[0,pts*1000,pts*1000,dur*1000,len(actual)] and int(fields[5],16)==zlib.adler32(actual,0)
  cases.append([i,pts,dur,len(actual),sha(actual)])
for k,raw,pts,dur in [('empty',b'',0,1),('style',b'{\\an8}x',0,1),('control',b'x\0',0,1),('blankline',b'x\n\ny',0,1),('utf8',b'\xff',0,1),('duration',b'x',0,0),('overflow',b'x',9223372036854775807,1),('xmlnonchar','\ufffe'.encode(),0,1),('expandedcap',b'&'*(256*1024//5),0,1)]:
 r=subprocess.run([a.candidate,'subtitle-encode','ttml',str(pts),str(dur)],input=raw,capture_output=True);assert r.returncode and not r.stdout,k
 reject.append(k)
r=subprocess.run([a.candidate,'subtitle-decode','ttml','0','1'],input=b'<span>text</span>',capture_output=True);assert r.returncode and not r.stdout
reject.append('decode-unsupported')
print(json.dumps(dict(profile='TTML plain Default-region elementary span encoder; not TTML document mux or decoder',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
