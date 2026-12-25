"""Demux, decode, timing and payload comparison to FFmpeg 9.1 for plain SAMI."""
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
 codec='sami';denom=1000
 for i,words in enumerate(["Hello, World","Two lines\nSecond","Unicode Ω","Привет, 雪","One\nTwo\nThree","Apostrophe's text","A, B, C"]):
   pts=1137*i;dur=231+i*11
   payload=f'<SYNC Start={pts}><P>'.encode()+words.replace('\n','<br>').encode()+b'\n'
   header=b'<SAMI>\n<BODY>\n'
   wire=header+payload+f'<SYNC Start={pts+dur}><P>Following\n</BODY>\n</SAMI>\n'.encode()
   inp=d/'x.smi';inp.write_bytes(wire)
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
 for k,raw,pts,dur in [
   ('no-sync',b'<P>Hello\n',0,1),('pts',b'<SYNC Start=1><P>Hello\n',0,1),
   ('noncanonical-start',b'<SYNC Start=00><P>Hello\n',0,1),
   ('overflow-start',b'<SYNC Start=9999999999999999999><P>Hello\n',0,1),
   ('class',b'<SYNC Start=0><P Class=EN>Hello\n',0,1),
   ('empty',b'<SYNC Start=0><P>\n',0,1),('multiclass',b'<SYNC Start=0><P>X<P>Y\n',0,1),
   ('style',b'<SYNC Start=0><P><i>X</i>\n',0,1),('entity',b'<SYNC Start=0><P>&nbsp;\n',0,1),
   ('spaces',b'<SYNC Start=0><P>A  B\n',0,1),('break',b'<SYNC Start=0><P>X<br>\n',0,1),
   ('physical-newline',b'<SYNC Start=0><P>X\nY\n',0,1),('no-lf',b'<SYNC Start=0><P>X',0,1),
   ('utf8',b'<SYNC Start=0><P>\xff\n',0,1),('duration',b'<SYNC Start=0><P>X\n',0,0),
   ('end-overflow',b'<SYNC Start=9223372036854775807><P>X\n',9223372036854775807,1)]:
   r=subprocess.run([a.candidate,'subtitle-decode',codec,str(pts),str(dur)],input=raw,capture_output=True);assert r.returncode and not r.stdout,k
   reject.append([codec,k])
 r=subprocess.run([a.candidate,'subtitle-encode',codec,'0','1'],input=b'x',capture_output=True);assert r.returncode and not r.stdout
 reject.append([codec,'encode-unsupported'])
print(json.dumps(dict(profile='SAMI elementary decode: canonical unstyled header, one SYNC/P paragraph, br line breaks, verified millisecond Start; no CSS/entities/language selection',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
