"""Demux, decode, timing and payload comparison to FFmpeg 9.1 for plain RealText."""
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
 codec='realtext';denom=100
 def ts(t):
  return f'{t//360000}:{(t//6000)%60:02}:{(t//100)%60:02}.{t%100:02}'
 def cue(pts,dur,words):
  return f'<time begin="{ts(pts)}" end="{ts(pts+dur)}"/>'.encode()+words.replace('\n','<br/>').encode()
 for i,words in enumerate(["Hello, World","Two lines\nSecond","Unicode Ω","Привет, 雪","One\nTwo\nThree","Apostrophe's text","A, B, C"]):
   pts=[1,234,5900,5999,6000,359999,360000][i];dur=231+i*11
   payload=cue(pts,dur,words)
   header=b'<window>\0'
   following=cue(pts+dur+10,100,'Following')+b'</window>'
   inp=d/'x.rt';inp.write_bytes(header[:-1]+payload+following)
   probe=json.loads(run([a.ffprobe,'-v','error','-f',codec,'-show_streams','-show_packets','-show_data_hash','sha256','-of','json',str(inp)]))
   assert probe['streams'][0]['time_base']==f'1/{denom}'
   assert probe['streams'][0]['extradata_hash'].split(':')[1]==sha(header)
   q=probe['packets'];assert len(q)==2 and int(q[0]['pts'])==pts and int(q[0]['duration'])==dur and q[0]['data_hash'].split(':')[1]==sha(payload)
   args=[a.ffmpeg,'-v','error','-f',codec,'-i',str(inp),'-map','0:s','-c:s','srt','-frames:s','1']
   expected=run(args+['-f','data','-'])
   actual=run([a.candidate,'subtitle-decode',codec,str(pts),str(dur)],payload)
   assert actual==expected==words.encode()
   frame=run(args+['-f','framecrc','-']).decode();line=[x for x in frame.splitlines() if not x.startswith('#')];assert len(line)==1 and '#tb 0: 1/1000000' in frame
   fields=[x.strip() for x in line[0].split(',')]
   assert list(map(int,fields[:5]))==[0,pts*(1000000//denom),pts*(1000000//denom),dur*(1000000//denom),len(actual)] and int(fields[5],16)==zlib.adler32(actual,0)
   cases.append([codec,i,pts,dur,len(actual),sha(actual)])
   assert int(q[1]['pts'])==pts+dur+10 and int(q[1]['duration'])==100 and q[1]['data_hash'].split(':')[1]==sha(following)
   assert run([a.candidate,'subtitle-decode',codec,str(pts+dur+10),'100'],following)==b'Following'
   both=[a.ffmpeg,'-v','error','-f',codec,'-i',str(inp),'-map','0:s','-c:s','srt']
   assert run(both+['-f','data','-'])==actual+b'Following'
   rows=[x for x in run(both+['-f','framecrc','-']).decode().splitlines() if not x.startswith('#')]
   assert len(rows)==2
   f2=[x.strip() for x in rows[1].split(',')]
   assert list(map(int,f2[:5]))==[0,(pts+dur+10)*10000,(pts+dur+10)*10000,1000000,9] and int(f2[5],16)==zlib.adler32(b'Following',0)
   cases.append([codec,'final',pts+dur+10,100,9,sha(b'Following')])
 for k,raw,pts,dur in [
   ('no-time',b'Hello',0,1),('pts',cue(1,1,'X'),0,1),('duration',cue(0,2,'X'),0,1),
   ('no-end',b'<time begin="0:00:00.00"/>X',0,1),('bad-minute',b'<time begin="0:60:00.00" end="0:00:00.01"/>X',0,1),
   ('bad-seconds',b'<time begin="0:00:60.00" end="0:00:00.01"/>X',0,1),
   ('empty',cue(0,1,''),0,1),('multi',cue(0,1,'X')+cue(0,1,'Y'),0,1),
   ('style',cue(0,1,'<i>X</i>'),0,1),('entity',cue(0,1,'&nbsp;'),0,1),
   ('space',cue(0,1,'A  B'),0,1),('break',cue(0,1,'X\n'),0,1),
   ('physical-newline',cue(0,1,'X')+b'\nY',0,1),('utf8',cue(0,1,'X')+b'\xff',0,1),
   ('zero-duration',cue(0,1,'X'),0,0),('end-overflow',cue(0,1,'X'),9223372036854775807,1)]:
   r=subprocess.run([a.candidate,'subtitle-decode',codec,str(pts),str(dur)],input=raw,capture_output=True);assert r.returncode and not r.stdout,k
   reject.append([codec,k])
 r=subprocess.run([a.candidate,'subtitle-encode',codec,'0','1'],input=b'x',capture_output=True);assert r.returncode and not r.stdout
 reject.append([codec,'encode-unsupported'])
print(json.dumps(dict(profile='RealText elementary plain decoder, bare window, canonical begin/end in centiseconds, one cue per packet, br breaks, optional final window closure',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
