import os,sys,struct,math,random,tempfile,subprocess,re,json,hashlib
from pathlib import Path
src=Path(sys.argv[1]); fm=str(Path(sys.argv[2]).resolve())
base=Path('ferrum-qualification-downloads/reference-rebuilt').resolve()
ff=str(base/'ffmpeg'); fp=str(base/'ffprobe')
def run(a,data=None):return subprocess.check_output(list(map(str,a)),input=data,stderr=subprocess.PIPE,timeout=45)
def hexd(t):return b''.join(bytes.fromhex(re.split(r'\s{2,}',l.split(':',1)[1].strip(),maxsplit=1)[0].replace(' ','')) for l in t.splitlines() if ':' in l)
checks=[]
for ch in [1,2]:
 for order in [1,9,16,30]:
  rate=48000;n=8192+83
  vals=[];rng=random.Random(6328)
  for i in range(n):
   x=round(30000*math.sin(i/15)+1000*math.sin(i/11));y=max(-32768,min(32767,x+rng.randrange(-7,8)))
   vals.extend((x,) if ch==1 else (x,y))
  raw=struct.pack('<%dh'%len(vals),*vals)
  m4a=src/'extra.m4a'
  run([ff,'-v','error','-y','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:0','-c:a','alac','-min_prediction_order',order,'-max_prediction_order',order,m4a],raw)
  j=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_data','-of','json',m4a]))
  cookie=hexd(j['streams'][0]['extradata']); pts=0;decoded=b'';sizes=[]
  for p in j['packets']:
   block=hexd(p['data']);frames=int(p['duration']);sizes.append(len(block))
   decoded+=run([fm,'alac-decode',rate,ch,frames,pts],struct.pack('>I',len(cookie))+cookie+block);pts+=frames
  assert decoded==raw,(ch,order)
  checks.append({'ch':ch,'prediction_order':order,'packet_bytes':sizes,'pcm_bytes':len(raw),'sha256':hashlib.sha256(raw).hexdigest()})
print(json.dumps(checks))
