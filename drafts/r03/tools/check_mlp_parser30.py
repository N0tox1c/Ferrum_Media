"""Bounded raw MLP/TrueHD access-unit framing, oracle FFmpeg 9.1 + ffprobe."""
import argparse,hashlib,json,struct,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert hashlib.sha256(Path(v).read_bytes()).hexdigest()==h
def run(cmd,data=None):return subprocess.check_output(cmd,input=data)
results=[];rejected=[]
with tempfile.TemporaryDirectory() as td:
 for kind in ('mlp','truehd'):
  for rate,ch in [(44100,1),(48000,2),(88200,2),(96000,6),(176400,1),(192000,6)]:
   n=2560
   raw=b''.join(struct.pack('<h',((i*73+7919*c)%32768)-16384) for i in range(n) for c in range(ch))
   f=Path(td)/('case.'+kind)
   coded=run([a.ffmpeg,'-v','error','-f','s16le','-ar',str(rate),'-ac',str(ch),'-i','-','-strict','-2','-c:a',kind,'-f',kind,'-'],raw);f.write_bytes(coded)
   info=json.loads(run([a.ffprobe,'-v','error','-f',kind,'-show_streams','-show_packets','-of','json',str(f)]));s=info['streams'][0];assert s['codec_name']==kind and int(s['sample_rate'])==rate and s['channels']==ch and s['time_base']==f'1/{rate}'
   expected=b'';end=0
   for q in info['packets']:
    offset,size,pts,dur=int(q['pos']),int(q['size']),int(q['pts']),int(q['duration']);part=coded[offset:offset+size];assert offset==end and len(part)==size and int(q['dts'])==pts
    mark=int('K' in q['flags']);time=int.from_bytes(part[2:4],'big');expected+=struct.pack('>QIIHHqBH',offset,size,rate,ch,dur,pts,mark,time)+part;end+=size
   assert end==len(coded)
   for chunk in (1,17,4096):
    out=run([a.candidate,kind+'-parse',str(chunk)],coded);assert out==expected,(kind,rate,ch,chunk)
   results.append({'codec':kind,'rate':rate,'channels':ch,'packets':len(info['packets']),'bytes':len(coded),'chunks':[1,17,4096],'sha256':hashlib.sha256(coded).hexdigest()})
   # Independent exact-byte oracle also decodes the source losslessly; no decoder claim for candidate.
   decoded=run([a.ffmpeg,'-v','error','-f',kind,'-i',str(f),'-f','s16le','-']);assert decoded==raw
   if rate==48000:
    baseline=coded;first=int.from_bytes(coded[:2],'big')&4095;first*=2
   if rate==192000:
    cmd=[a.candidate,kind+'-parse','19'];other='truehd' if kind=='mlp' else 'mlp'
    # Preserve sync parity when mutating the directory to test its independent bounds.
    bad_ptr=bytearray(baseline);bad_ptr[32:34]=b'\x20\x00';bad_extra=bytearray(baseline);bad_extra[32]^=0x80
    def repack_nibble(b):
     b[0]&=15;v=0
     for x in b[:4]+b[32:34]:v^=x^(x>>4)
     b[0]|=(15^(v&15))<<4
     return bytes(b)
    cases=[('pointer-zero',repack_nibble(bad_ptr),cmd),('extra-dir-word',repack_nibble(bad_extra),cmd),('wrong-kind',baseline,[a.candidate,other+'-parse','19']),('minor-first',baseline[first:],cmd),('truncated',baseline[:-1],cmd),('zero-extent',b'\0\0'+baseline[2:],cmd),('crc',baseline[:30]+bytes([baseline[30]^1])+baseline[31:],cmd),('nibble',bytes([baseline[0]^0x10])+baseline[1:],cmd),('signature',baseline[:12]+b'\0'+baseline[13:],cmd),('changed-profile',baseline+coded,cmd)]
    for why,invalid,command in cases:
     v=subprocess.run(command,input=invalid,capture_output=True);assert v.returncode and not v.stdout,(kind,why);rejected.append((kind,why))
print(json.dumps(dict(cases=results,rejected=rejected,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha)))
