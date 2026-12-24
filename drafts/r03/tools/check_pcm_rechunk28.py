"""FFmpeg9.1 framehash oracle for bounded PCM s16le rechunk, pad=0."""
import argparse,hashlib,json,pathlib,subprocess,struct
a=argparse.ArgumentParser()
for k in ('ffmpeg','candidate','ffmpeg-sha','candidate-sha'):a.add_argument('--'+k,required=True)
a=a.parse_args();ff=str(pathlib.Path(a.ffmpeg).resolve());fm=str(pathlib.Path(a.candidate).resolve())
def sha(b):return hashlib.sha256(b).hexdigest()
def run(cmd,b=b''):return subprocess.run(cmd,input=b,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True,timeout=45).stdout
assert sha(pathlib.Path(ff).read_bytes())==a.ffmpeg_sha and sha(pathlib.Path(fm).read_bytes())==a.candidate_sha
cases=[];rejected=[]
for rate in (8000,44100,48000,96000):
 for ch in (1,2):
  for n in (1,73,1024,4096):
   frames=1229;raw=bytes((31*i+int(i/17))%256 for i in range(frames*ch*2))
   ref=run([ff,'-v','error','-f','s16le','-ar',str(rate),'-ac',str(ch),'-i','pipe:0','-map','0:a','-c','copy','-bsf:a',f'pcm_rechunk=nb_out_samples={n}:pad=0','-f','framehash','pipe:1'],raw)
   records=[];pos=0
   for ln in ref.decode().splitlines():
    if ln.startswith('#') or not ln.strip():continue
    _,dts,pts,dur,size,h=[x.strip() for x in ln.split(',')]
    assert int(pts)==int(dts)==pos//(ch*2);assert int(dur)*ch*2==int(size)
    records.append((int(size),h));pos+=int(size)
   assert pos==len(raw)
   for step in (27,511,1229):
    chunks=[raw[i:i+step*ch*2] for i in range(0,len(raw),step*ch*2)]
    out=run([fm,'pcm-rechunk',str(rate),str(ch),str(n)],b''.join(struct.pack('<I',len(x))+x for x in chunks))
    p=0;actual=[]
    while p<len(out):
     size=struct.unpack_from('<I',out,p)[0];p+=4;assert 0<size<=len(out)-p;actual.append((size,sha(out[p:p+size])));p+=size
    assert actual==records
    cases.append(dict(rate=rate,channels=ch,samples=n,input_chunk=step,packets=len(records),bytes=len(raw)))
for rate,ch,n,b in [(0,1,1,b'123'),(8000,3,1,b'123'),(8000,1,0,b'123'),(8000,1,1,b'\1\0\0\0A'),(8000,1,1,b'\2\0\0\0A'),(8000,1,8193,b'123')]:
 r=subprocess.run([fm,'pcm-rechunk',str(rate),str(ch),str(n)],input=b,capture_output=True,timeout=15);assert r.returncode and not r.stdout;rejected.append([rate,ch,n,b.hex()])
print(json.dumps(dict(passed=len(cases),cases=cases,rejected=rejected,reference=a.ffmpeg_sha,candidate=a.candidate_sha)))
