"""Raw FLAC parser oracle: FFmpeg 9.1 frame encoding and ffprobe packet facts."""
import argparse,hashlib,json,math,struct,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert hashlib.sha256(Path(v).read_bytes()).hexdigest()==h
def run(cmd,data=None):return subprocess.check_output(cmd,input=data)
results=[];rejected=[]
with tempfile.TemporaryDirectory() as td:
 for width in (16,24,32):
  for ch,rate in ((1,44100),(2,48000)):
   n=10000;size=2 if width==16 else 4;stride=1 if width==16 else (1<<(32-width));fmt='s16le' if width==16 else 's32le';code='h' if width==16 else 'i';samples=[(((i*73+7919*c+((i%17)*31))%(1<<width))-(1<<(width-1)))*stride for i in range(n)for c in range(ch)]
   raw=struct.pack('<'+code*len(samples),*samples);f=Path(td)/'frame.flac';coded=run([a.ffmpeg,'-v','error','-f',fmt,'-ar',str(rate),'-ac',str(ch),'-i','-','-bits_per_raw_sample',str(width),'-c:a','flac','-frame_size','1024','-strict','-2','-f','flac','-'],raw);f.write_bytes(coded)
   info=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-of','json',str(f)]));s=info['streams'][0];assert s['codec_name']=='flac' and int(s['sample_rate'])==rate and s['channels']==ch and int(s['bits_per_raw_sample'])==width and s['time_base']==f'1/{rate}'
   expected=b'';raw_au=b'';frames=[];end=0
   for i,q in enumerate(info['packets']):
    p0,sz,pts,dur=int(q['pos']),int(q['size']),int(q['pts']),int(q['duration']);part=coded[p0:p0+sz];assert len(part)==sz and int(q['dts'])==pts and part[:2]==b'\xff\xf8';assert part[4]==i # fixture <128 fixed-block frame indices
    expected+=struct.pack('>QIIqQB',end,sz,dur,pts,i,0)+part;end+=sz;raw_au+=part;frames.append(part)
   assert sum(int(x['duration']) for x in info['packets'])==n
   for chunk in (1,17,4096):
    cmd=[a.candidate,'flac-parse',str(rate),str(ch),str(width),str(chunk)];out=run(cmd,raw_au);assert out==expected,(width,ch,chunk)
   # Independent reference decode ensures the authored signal remains lossless.
   decoded=run([a.ffmpeg,'-v','error','-i',str(f),'-f',fmt,'-']);assert decoded==raw
   results.append({'width':width,'channels':ch,'rate':rate,'packets':len(frames),'bytes':len(raw_au),'chunks':[1,17,4096],'sha256':hashlib.sha256(raw_au).hexdigest()})
   if width==16 and ch==2:
    invalid=[('container-header',coded,cmd),('truncated',raw_au[:-1],cmd),('crc',frames[0][:-1]+bytes([frames[0][-1]^1])+b''.join(frames[1:]),cmd),('repeat',frames[0]+raw_au,cmd),('skip',frames[0]+b''.join(frames[2:]),cmd),('short-followed',frames[-2]+frames[-1]+frames[-1],cmd),('rate',raw_au,[a.candidate,'flac-parse','44100','2','16','4096']),('channels',raw_au,[a.candidate,'flac-parse','48000','1','16','4096']),('width',raw_au,[a.candidate,'flac-parse','48000','2','24','4096'])]
    for why,broken,command in invalid:
     v=subprocess.run(command,input=broken,capture_output=True);assert v.returncode and not v.stdout,(why,v.returncode);rejected.append(why)
# Independently authored constant-subframe variable-block sequence per RFC 9639;
# FFmpeg parses and losslessly decodes it, with no candidate encoder dependency.
def crc(data,poly,width):
 r=0;mask=(1<<width)-1;high=1<<(width-1)
 for x in data:
  r^=x<<(width-8)
  for _ in range(8):r=((r<<1)^ (poly if r&high else 0))&mask
 return r
def var_frame(n,pos,v):
 h=b"\xff\xf9\x6a\x08"+chr(pos).encode()+bytes([n-1]);h+=bytes([crc(h,7,8)])
 body=h+b"\0"+struct.pack('>h',v);return body+struct.pack('>H',crc(body,0x8005,16))
lengths=(160,96,128);values=(-321,17,456);offset=0;frames=[];expected=b'';raw_pcm=b'';raw_au=b''
for n,v in zip(lengths,values):
 frame=var_frame(n,offset,v);expected+=struct.pack('>QIIqQB',len(raw_au),len(frame),n,offset,offset,1)+frame;frames.append(frame);raw_au+=frame;raw_pcm+=struct.pack('<h',v)*n;offset+=n
streaminfo=struct.pack('>HH',min(lengths),max(lengths))+min(map(len,frames)).to_bytes(3,'big')+max(map(len,frames)).to_bytes(3,'big')+struct.pack('>Q',(48000<<44)|(15<<36)|offset)+b"\0"*16
container=b"fLaC\x80\x00\x00\x22"+streaminfo+raw_au
with tempfile.TemporaryDirectory() as td:
 f=Path(td)/'variable.flac';f.write_bytes(container);info=json.loads(run([a.ffprobe,'-v','error','-show_packets','-of','json',str(f)]));packets=info['packets'];assert len(packets)==3
 assert [int(q['duration'])for q in packets]==list(lengths) and [int(q['pts'])for q in packets]==[0,160,256]
 assert b''.join(container[int(q['pos']):int(q['pos'])+int(q['size'])]for q in packets)==raw_au
 assert run([a.ffmpeg,'-v','error','-i',str(f),'-f','s16le','-'])==raw_pcm
for chunk in (1,17,4096):
 cmd=[a.candidate,'flac-parse','48000','1','16',str(chunk)];assert run(cmd,raw_au)==expected
results.append({'width':16,'channels':1,'rate':48000,'mode':'variable','packets':3,'bytes':len(raw_au),'chunks':[1,17,4096],'sha256':hashlib.sha256(raw_au).hexdigest()})
v=subprocess.run(cmd,input=frames[0]+var_frame(96,161,17)+frames[2],capture_output=True);assert v.returncode and not v.stdout;rejected.append('variable-gap')
print(json.dumps(dict(cases=results,rejected=rejected,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha)))
