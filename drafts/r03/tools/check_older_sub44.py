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
 for codec in ('subviewer1','vplayer','stl'):
  denom=1 if codec=='subviewer1' else 100
  sep='|'
  for i,words in enumerate(["Hello, World","Two lines\nSecond","Unicode Ω","Привет, 雪","One\nTwo\nThree","Apostrophe's text","A, B, C"]):
   pts=denom*(i+1);dur=denom;payload=words.replace('\n',sep).encode()
   def ts(n):return f'00:00:{n//denom:02}'
   if codec=='subviewer1':
    wire=f'[{ts(pts)}]\n'+payload.decode()+f'\n[{ts(pts+dur)}]\n'
    payload+=b'\0'
   elif codec=='vplayer':wire=f'{ts(pts)}:'+payload.decode()+f'\n{ts(pts+dur)}:Following cue\n'
   else:wire=f'{ts(pts)}:00 , {ts(pts+dur)}:00 , '+payload.decode()+'\n'
   inp=d/'x.txt';inp.write_text(wire,encoding='utf-8')
   probe=json.loads(run([a.ffprobe,'-v','error','-f',codec,'-show_streams','-show_packets','-show_data_hash','sha256','-of','json',str(inp)]))
   assert probe['streams'][0]['time_base']==f'1/{denom}'
   q=probe['packets'];assert len(q)==(2 if codec=='vplayer' else 1) and int(q[0]['pts'])==pts and int(q[0]['duration'])==dur and q[0]['data_hash'].split(':')[1]==sha(payload)
   args=[a.ffmpeg,'-v','error','-f',codec,'-i',str(inp),'-map','0:s','-c:s','srt','-frames:s','1']
   expected=run(args+['-f','data','-'])
   actual=run([a.candidate,'subtitle-decode',codec,str(pts),str(dur)],payload)
   assert actual==expected==words.encode()
   frame=run(args+['-f','framecrc','-']).decode();line=[x for x in frame.splitlines() if not x.startswith('#')];assert len(line)==1 and '#tb 0: 1/1000000' in frame
   fields=[x.strip() for x in line[0].split(',')]
   assert list(map(int,fields[:5]))==[0,pts*(1000000//denom),pts*(1000000//denom),dur*(1000000//denom),len(actual)] and int(fields[5],16)==zlib.adler32(actual,0)
   cases.append([codec,i,pts,dur,len(actual),sha(actual)])
  for k,raw,pts,dur in [('empty',b'',0,1),('style',b'{y:i}x',0,1),('italic',b'/italic',0,1),('control',b'x\0',0,1),('blankline',(sep+sep).join(['x','y']).encode(),0,1),('physicalnewline',b'x\ny',0,1),('utf8',b'\xff',0,1),('duration',b'x',0,0),('overflow',b'x',9223372036854775807,1),('tag',b'[i]x',0,1)]:
   if codec=='subviewer1':raw+=b'\0'
   r=subprocess.run([a.candidate,'subtitle-decode',codec,str(pts),str(dur)],input=raw,capture_output=True);assert r.returncode and not r.stdout,k
   reject.append([codec,k])
  if codec=='subviewer1':
   for k,raw in [('missing-nul',b'x'),('double-nul',b'x\0\0')]:
    r=subprocess.run([a.candidate,'subtitle-decode',codec,'0','1'],input=raw,capture_output=True);assert r.returncode and not r.stdout,k
    reject.append([codec,k])
  r=subprocess.run([a.candidate,'subtitle-encode',codec,'0','1'],input=b'x',capture_output=True);assert r.returncode and not r.stdout
  reject.append([codec,'encode-unsupported'])
print(json.dumps(dict(profile='SubViewer1 1/1 with terminal NUL, VPlayer/STL 1/100 plain elementary payload decoders; explicit positive timing and pipe line breaks only',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
