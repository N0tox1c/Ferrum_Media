"""SBC raw parser: signed-source synthetic encoder and ffprobe packet boundaries."""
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
for rate in (16000,32000,44100,48000):
 for ch in (1,2):
  pcm=bytes((i*71+i//29)&255 for i in range(4096*2*ch))
  b=run([a.ffmpeg,'-v','error','-f','s16le','-ar',str(rate),'-ac',str(ch),'-i','-','-c:a','sbc','-b:a','96k','-f','sbc','-'],pcm)
  ref=json.loads(run([a.ffprobe,'-v','error','-f','sbc','-show_packets','-show_data_hash','sha256','-of','json','-'],b))['packets'];want=b'';off=0
  for pkt in ref:
   n=int(pkt['size']);f=b[off:off+n];assert int(pkt['pos'])==off and sha(f)==pkt['data_hash'].split(':')[1];want+=struct.pack('<I',n)+f;off+=n
  assert len(ref)>1 and off==len(b)
  for c in (1,3,7,128,4096):
   assert run([a.candidate,'sbc-parse36',str(c)],b)==want;cases.append([rate,ch,c,len(ref)])
for name,v in [('empty',b''),('truncated',b[:-1]),('crc',b[:3]+bytes([b[3]^1])+b[4:]),('msbc',bytes([0xad])+b[1:]),('pool',b[:2]+b'\x00'+b[3:])]:
 assert subprocess.run([a.candidate,'sbc-parse36','7'],input=v,capture_output=True).returncode;reject.append(name)
print(json.dumps(dict(cases=cases,rejected=reject)))
