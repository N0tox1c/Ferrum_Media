"""FFprobe coded interior durations from synthetic-silence Vorbis streams."""
import argparse,hashlib,json,pathlib,subprocess,tempfile,struct
a=argparse.ArgumentParser()
for k in ('ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha','producer','producer-sha','candidate','candidate-sha'):a.add_argument('--'+k,required=True)
a=a.parse_args();fp=a.ffprobe;fm=a.candidate;gen=a.producer
def sha(x):return hashlib.sha256(x).hexdigest()
for k in ('ffmpeg','ffprobe','producer','candidate'):
 assert sha(pathlib.Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.run(cmd,input=b,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True,timeout=60).stdout
def raw(x):return bytes.fromhex(''.join(i.split(':',1)[1].split('  ')[0].strip().replace(' ','') for i in x.strip().splitlines()))
def rec(b):return struct.pack('<I',len(b))+b
cases=[];rejected=[]
with tempfile.TemporaryDirectory() as d:
 d=pathlib.Path(d);s=d/'s.ogg'
 for rate in (44100,48000):
  for ch in ('mono','stereo'):
   run([gen,'-v','error','-f','lavfi','-i',f'anullsrc=r={rate}:cl={ch}','-t','0.2','-c:a','libvorbis','-y',str(s)])
   j=json.loads(run([fp,'-v','error','-show_streams','-show_packets','-show_data','-of','json',str(s)]));extra=raw(j['streams'][0]['extradata']);packets=[raw(x['data']) for x in j['packets']]
   assert all(len(b)==int(x['size']) for b,x in zip(packets,j['packets']))
   out=run([fm,'vorbis-parse'],rec(extra)+b''.join(map(rec,packets)))
   actual=struct.unpack('<%dI'%len(packets),out);assert actual[0]==0 and len(actual)>3
   ref=[int(x['duration']) for x in j['packets']]
   assert tuple(ref[1:-1])==actual[1:-1],(ref,actual)
   cases.append(dict(rate=rate,channels=ch,packets=len(packets),interior=len(packets)-2,coded_samples=actual,reference_duration=ref))
 for b,why in [(rec(b'bad'),'bad_config'),(rec(extra)+rec(b'\x01'),'header_as_audio'),(rec(extra)+rec(b''),'empty_packet'),(rec(extra)+b'\x01\0\0','truncated')]:
  r=subprocess.run([fm,'vorbis-parse'],input=b,capture_output=True,timeout=10);assert r.returncode and not r.stdout;rejected.append(why)
 print(json.dumps(dict(passed=len(cases),cases=cases,rejected=rejected)))
