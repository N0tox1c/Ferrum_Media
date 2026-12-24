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
 for i,words in enumerate(["Hello, World","Two lines|Second","Unicode Ω","Привет, 雪","One|Two|Three","Quote: \"A\" and apostrophe'","A, B, C"]):
  pts=25+i*5;dur=30;payload=words.encode()
  inp=d/'x.sub';inp.write_text(f'{{1}}{{1}}25.000\n{{{pts}}}{{{pts+dur}}}{words}\n',encoding='utf-8')
  probe=json.loads(run([a.ffprobe,'-v','error','-f','microdvd','-show_streams','-show_packets','-show_data_hash','sha256','-of','json',str(inp)]))
  assert probe['streams'][0]['time_base']=='1/25'
  q=probe['packets'];assert len(q)==1 and int(q[0]['pts'])==pts and int(q[0]['duration'])==dur and q[0]['data_hash'].split(':')[1]==sha(payload)
  args=[a.ffmpeg,'-v','error','-f','microdvd','-i',str(inp),'-map','0:s','-c:s','srt']
  expected=run(args+['-f','data','-'])
  actual=run([a.candidate,'subtitle-decode','microdvd',str(pts),str(dur)],payload)
  assert actual==expected==words.replace('|','\n').encode()
  frame=run(args+['-f','framecrc','-']).decode();line=[x for x in frame.splitlines() if not x.startswith('#')];assert len(line)==1 and '#tb 0: 1/1000000' in frame
  fields=[x.strip() for x in line[0].split(',')]
  assert list(map(int,fields[:5]))==[0,pts*40000,pts*40000,dur*40000,len(actual)] and int(fields[5],16)==zlib.adler32(actual,0)
  cases.append([i,pts,dur,len(actual),sha(actual)])
for k,raw,pts,dur in [('empty',b'',0,1),('style',b'{y:i}x',0,1),('italic',b'/italic',0,1),('control',b'x\0',0,1),('blankline',b'x||y',0,1),('physicalnewline',b'x\ny',0,1),('utf8',b'\xff',0,1),('duration',b'x',0,0),('overflow',b'x',9223372036854775807,1),('edgemargin',b' x',0,1)]:
 r=subprocess.run([a.candidate,'subtitle-decode','microdvd',str(pts),str(dur)],input=raw,capture_output=True);assert r.returncode and not r.stdout,k
 reject.append(k)
r=subprocess.run([a.candidate,'subtitle-encode','microdvd','0','1'],input=b'x',capture_output=True);assert r.returncode and not r.stdout
reject.append('encode-unsupported')
print(json.dumps(dict(profile='MicroDVD plain 25fps elementary payload decoder, explicit frame tick timing, pipe linebreaks only',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
