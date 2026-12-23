"""Integrity/interoperability check: caller writes STREAMINFO; FFmpeg only decodes."""
from pathlib import Path
import array,hashlib,json,random,subprocess,sys
D=Path(__file__).parent.resolve()
ref=Path(sys.argv[1]).resolve(); own=Path(sys.argv[2]).resolve() if len(sys.argv)>2 else D/'target/release/fm-codec-fixture'
sha=lambda p: hashlib.sha256(Path(p).read_bytes()).hexdigest()
def run(cmd,inp):
 p=subprocess.run(cmd,input=inp,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=False)
 assert p.returncode==0,(cmd,p.stderr.decode(errors='replace'));return p.stdout
def streaminfo(sizes,frames,rate,ch,raw):
 n=sum(sizes)
 def be(v,s):return v.to_bytes(s,'big')
 # last frame may contain fewer than 16 samples; unknown min/max framesize
 info=be(min(x for x in sizes if x>=16),2)+be(max(sizes),2)+be(min(map(len,frames)),3)+be(max(map(len,frames)),3)+be((rate<<44)|((ch-1)<<41)|(15<<36)|n,8)+hashlib.md5(raw).digest()
 return b'fLaC\x80\x00\x00\x22'+info+b''.join(frames)
def pcm(kind,n,ch):
 r=random.Random((kind+5)*2343)
 a=array.array('h')
 for t in range(n):
  vals=( -32768 if t%2==0 else 32767, 276, t%50-25, (t%32-16)**2, (t%32-16)**3, r.randint(-32768,32767), -22 if t<n//2 else 22 )
  for c in range(ch):a.append(vals[(kind+c)%len(vals)])
 if sys.byteorder!='little':a.byteswap()
 return a.tobytes()
meta=[]
for ir in (8000,44100,111000,12345,384000,123457):
 for ch in (1,2):
  sizes=(16,127,255,256,257,511,4096,7)
  n=0; raw=b''; frame=[]
  for k,l in enumerate(sizes):
   block=pcm(k%7,l,ch);f=run([own,'flac-encode',str(ir),str(ch),str(n)],block)
   assert f[:2]==b'\xff\xf9'
   # Check both implementations through their actual registry/CLI entry.
   assert run([own,'flac-decode',str(ir),str(ch),str(l),str(n)],f)==block
   raw+=block;frame.append(f);n+=l
  stream=streaminfo(sizes,frame,ir,ch,raw)
  decoded=run([ref,'-nostdin','-v','error','-xerror','-err_detect','crccheck+explode','-f','flac','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],stream)
  assert decoded==raw,(ir,ch,len(decoded),len(raw))
  meta.append(dict(rate=ir,channels=ch,blocks=len(sizes),per_channel=n,byte_exact_samples=n*ch,bytes=len(raw),coded_frame_bytes=sum(map(len,frame)),pcm_sha256=hashlib.sha256(raw).hexdigest()))
print(json.dumps(dict(profile='native FLAC frame encoder, independent metadata + MD5 + CRC-checked decode',reference=run([ref,'-version'],b'').decode().splitlines()[0],reference_sha256=sha(ref),candidate_sha256=sha(own),byte_exact_samples=sum(x['byte_exact_samples'] for x in meta),blocks=sum(x['blocks'] for x in meta),cases=meta),indent=2))
