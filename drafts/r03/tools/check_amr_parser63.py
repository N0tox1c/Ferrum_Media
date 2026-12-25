"""AMR storage frame parser vs pinned FFprobe 9.1; pinned local encoders generate synthetic speech/DTX."""
import argparse,ctypes as c,hashlib,json,subprocess,struct
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,data=b''):return subprocess.check_output(cmd,input=data,stderr=subprocess.PIPE,timeout=60)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
pins={
 False:('/lib/x86_64-linux-gnu/libopencore-amrnb.so.0','4d712e4a7d1e40f2d1a3cad7ada01e01ad1d40d5fde85c1ee6fe96eb5101a0ed'),
 True:('/lib/x86_64-linux-gnu/libvo-amrwbenc.so.0','f97adfcb0d70d503fa74b9ea809d2b071286d83b63b612d2d2745d731d74892b')
}
def generate(wb,dtx,seed):
 name,h=pins[wb];assert sha(Path(name).read_bytes())==h
 l=c.CDLL(name);pre='E_IF_' if wb else 'Encoder_Interface_'
 init=getattr(l,pre+'init');init.restype=c.c_void_p
 if not wb:init.argtypes=[c.c_int]
 enc=getattr(l,pre+('encode' if wb else 'Encode'));enc.argtypes=[c.c_void_p,c.c_int,c.POINTER(c.c_short),c.POINTER(c.c_ubyte),c.c_int];enc.restype=c.c_int
 end=getattr(l,pre+'exit');end.argtypes=[c.c_void_p];end.restype=None
 s=init() if wb else init(int(dtx));assert s
 buf=(c.c_ubyte*64)();frames=[];N=320 if wb else 160
 try:
  for i in range(50 if dtx else 18):
   raw=(c.c_short*N)(*[0 if dtx else ((j*79+i*53+seed)%15000)-7500 for j in range(N)])
   m=0 if dtx else i%(9 if wb else 8)
   n=enc(s,m,raw,buf,int(dtx and wb));assert 1<=n<=61
   frames.append(bytes(buf[:n]))
 finally:end(s)
 return frames
cases=[];reject=[];saved={}
for wb in (False,True):
 band='wb' if wb else 'nb';rate=16000 if wb else 8000;duration=rate//50
 magic=b'#!AMR-WB\n' if wb else b'#!AMR\n'
 for dtx in (False,True):
  for seed in (17,53):
   frames=generate(wb,dtx,seed);wire=b''.join(frames)
   modes={(f[0]>>3)&15 for f in frames};assert modes==({0,9 if wb else 8,15} if dtx else set(range(9 if wb else 8)))
   meta=json.loads(run([a.ffprobe,'-v','error','-f','amr','-show_packets','-show_streams','-show_entries','packet=size,pts,dts,duration,data_hash:stream=sample_rate,channels,time_base','-show_data_hash','SHA256','-of','json','pipe:0'],magic+wire))
   st=meta['streams'][0];assert (int(st['sample_rate']),st['channels'],st['time_base'])==(rate,1,f'1/{rate}')
   expected=b''
   assert len(meta['packets'])==len(frames)
   for i,(q,f) in enumerate(zip(meta['packets'],frames)):
    assert [int(q[k]) for k in ('size','pts','dts','duration')]==[len(f),i*duration,i*duration,duration]
    assert q['data_hash']=='SHA256:'+sha(f)
    expected+=struct.pack('<IqqB',len(f),i*duration,duration,(f[0]>>3)&15)+f
   for n in (1,2,7,128,4096,65536):
    got=run([a.candidate,'amr-parse63',band,str(n)],wire);assert got==expected
    cases.append([band,dtx,seed,n,len(frames),sha(got)])
   if not dtx:saved[band]=frames[0]
 b=saved[band]
 for label,wire in [('empty',b''),('truncated',b[:-1]),('file-magic',magic+b),('reserved-top',bytes([b[0]|128])+b[1:]),('reserved-low',bytes([b[0]|1])+b[1:]),('bad-quality',bytes([b[0]&~4])+b[1:]),('reserved-type',bytes([0x54 if wb else 0x4c])+b[1:]),('nonzero-pad',b[:-1]+bytes([b[-1]|1])),('tail',b+b'\0'),('wrong-band-mode',b'\x74')]:
  for n in (1,7,65536):
   r=subprocess.run([a.candidate,'amr-parse63',band,str(n)],input=wire,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append([band,label,n])
print(json.dumps(dict(profile='AMR NB/WB mono storage speech/SID/NO_DATA Q1 frames, mode switching, padding validation and exact 20ms sample clock; no RTP, bad quality, speech_lost or entropy',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,fixture_pins=pins,cases=cases,reject=reject)))
