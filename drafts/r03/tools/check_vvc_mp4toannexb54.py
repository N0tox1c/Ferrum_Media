"""Wave29 VVC length-prefixed IDR packet converter, actual MOV mux/demux oracle."""
import argparse,hashlib,json,random,subprocess,struct,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,data=b''):return subprocess.check_output(cmd,input=data,stderr=subprocess.PIPE,timeout=60)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
def pixels(b):return run([a.ffmpeg,'-v','error','-f','vvc','-i','pipe:0','-pix_fmt','yuv420p10le','-f','rawvideo','pipe:1'],b)
def dump(s):
 return bytes.fromhex(''.join(line.split(': ',1)[1].split('  ',1)[0].replace(' ','') for line in s.strip().splitlines()))
def wrap(c,b):return struct.pack('<I',len(c))+c+b
cases=[];reject=[]
with tempfile.TemporaryDirectory() as d:
 d=Path(d)
 for k in ('flat','ramp','noise'):
  rng=random.Random(42);samples=[513 if k=='flat' else 64+(i*13+i//64*7)%876 if k=='ramp' else rng.randrange(64,941) for i in range(6144)]
  raw=struct.pack('<%dH'%len(samples),*samples)
  original=run([a.candidate,'video-encode','vvc','yuv420p10le','64','64'],raw)
  baseline=pixels(original);assert len(baseline)==12288
  for aud in (False,True):
   source=(bytes.fromhex('0000000100a188') if aud else b'')+original
   for tag in ('vvc1','vvi1'):
    mp4=d/'in.mp4';nop=d/'nop.mp4'
    run([a.ffmpeg,'-v','error','-f','vvc','-i','pipe:0','-c','copy','-tag:v',tag,'-f','mp4',str(mp4),'-y'],source)
    run([a.ffmpeg,'-v','error','-i',str(mp4),'-c','copy','-bsf:v','filter_units=remove_types=14|15|16','-tag:v',tag,'-f','mp4',str(nop),'-y'])
    for inband,path in [(True,mp4),(False,nop)]:
     meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_data','-show_data_hash','SHA256','-of','json',str(path)]))
     s=meta['streams'][0];q=meta['packets'];assert s['codec_tag_string']==tag and len(q)==1 and 'K' in q[0]['flags']
     config=dump(s['extradata']);payload=dump(q[0]['data']);assert sha(config)==s['extradata_hash'].split(':')[1] and sha(payload)==q[0]['data_hash'].split(':')[1]
     assert len(config)==70 and config[16]==(0x8e if tag=='vvc1' else 0x0e)
     expected=run([a.ffmpeg,'-v','error','-i',str(path),'-c','copy','-bsf:v','vvc_mp4toannexb','-f','vvc','pipe:1'])
     actual=run([a.candidate,'vvc-mp4toannexb54'],wrap(config,payload))
     assert actual==expected and pixels(actual)==baseline,(k,aud,tag,inband)
     cases.append([k,aud,tag,inband,len(actual),sha(actual)])
     for label,b in [('empty',b''),('truncated_config',wrap(config[:-1],payload)),('wrong_ptl',wrap(bytes([config[0]^2])+config[1:],payload)),('duplicate_array',wrap(config+config[16:],payload)),('bad_array_type',wrap(config[:16]+bytes([config[16]^1])+config[17:],payload)),('mixed_completeness',wrap(config[:16]+bytes([config[16]^128])+config[17:],payload)),('truncated_packet',wrap(config,payload[:-1])),('zero_nal',wrap(config,b'\0\0\0\0'+payload)),('duplicate_sample',wrap(config,payload+payload)),('bad_nal_length',wrap(config,b'\xff\xff\xff\xff'+payload[4:])),('trailing_zero',wrap(config,payload+b'\0')),('cap',wrap(config,payload+b'\xff'*16384))]:
      r=subprocess.run([a.candidate,'vvc-mp4toannexb54'],input=b,capture_output=True,timeout=15);assert r.returncode and not r.stdout,(k,label)
      reject.append([k,aud,tag,inband,label])
print(json.dumps(dict(profile='Wave29 canonical vvcC 4-byte NAL lengths, vvc1/vvi1, optional AUD, optional exact VPS/SPS/PPS in-band; exact oracle duplicate sets before PH; no container or arbitrary VVC support',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
