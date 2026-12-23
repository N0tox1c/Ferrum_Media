from pathlib import Path
import hashlib,sys,subprocess,json
from fractions import Fraction
d=Path(__file__).parent.resolve()
r=d.parent/'reference-rebuilt'
main=Path(sys.argv[1]).resolve() if len(sys.argv)>1 else None
sha=lambda p: hashlib.sha256(Path(p).read_bytes()).hexdigest()
def run(cmd,inp):
 p=subprocess.run(cmd,input=inp,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=False);assert p.returncode==0,(cmd,p.stderr.decode(errors='replace'));return p.stdout
cases=[]
for f in sorted(d.glob('*.mp3')):
 data=f.read_bytes();ref=json.loads(run([r/'ffprobe','-v','error','-f','mp3','-show_packets','-show_streams','-of','json','pipe:0'],data))
 stream=ref['streams'][0];sr=int(stream['sample_rate']);base=Fraction(stream['time_base']);timescale=base*sr
 known=ref['packets'];out=run([d/'parser_cli'],data).decode().splitlines();caps=[]
 cli=run([main,'mp3-parse'],data).decode().splitlines() if main else None
 assert len(out)==len(known) and (cli is None or len(cli)==len(known))
 total=0;offset=0
 for i,(q,l) in enumerate(zip(known,out)):
  b,sz,rate,ch,n,pts,dur,br,version,payload=l.split()
  b,sz,rate,ch,n,pts,dur,br=map(int,(b,sz,rate,ch,n,pts,dur,br))
  assert len(bytes.fromhex(payload))==sz and bytes.fromhex(payload)==data[b:b+sz]
  assert b==offset==int(q['pos']) and int(q['size'])==sz and rate==sr and ch==stream['channels']
  assert pts==total==int(q['pts'])*timescale and n==dur==int(q['duration'])*timescale
  if cli: assert list(map(int,cli[i].split()))==[sz,rate,ch,n,pts,dur]
  offset+=sz;total+=n;caps.append(br)
 assert offset==len(data)
 cases.append({'fixture':f.name,'mpeg':version,'rate_hz':sr,'channels':ch,'kbps':sorted(set(caps)),'packets':len(out),'coded_samples_per_channel':total,'encoded_bytes':offset,'sha256':sha(f)})
print(json.dumps(dict(tool_sha256=sha(d/'parser_cli'),candidate_sha256=sha(main) if main else None,reference_ffprobe_sha256=sha(r/'ffprobe'),reference_ffmpeg_sha256=sha(r/'ffmpeg'),total_packets=sum(c['packets'] for c in cases),preserved_bytes=sum(c['encoded_bytes'] for c in cases),timed_samples_per_channel_total=sum(c['coded_samples_per_channel'] for c in cases),cases=cases),indent=2))
