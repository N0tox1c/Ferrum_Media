"""FFmpeg9.1 independent MOV decoder of actual native delta samples."""
import argparse,hashlib,json,random,struct,subprocess,tempfile
from pathlib import Path
from check_wave08_qtrle import get_atom
p=argparse.ArgumentParser()
for v in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+v,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
def run(cmd,b=None,ok=True):
 r=subprocess.run(cmd,input=b,capture_output=True,timeout=60)
 assert ((r.returncode==0) if ok else (r.returncode!=0 and not r.stdout)),(cmd,r.returncode,r.stderr[:350])
 return r.stdout
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
for v,t in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((t+' version 9.1 ').encode())
def split(b):
 out=[]
 while b:
  n=int.from_bytes(b[:4],'big');assert 7<=n<=len(b)
  out.append(b[:n]);b=b[n:]
 return out
def probe(path):
 j=json.loads(run([a.ffprobe,'-v','error','-show_streams','-show_packets','-of','json',str(path)]))
 b=path.read_bytes();return j['streams'][0],j['packets'],[b[int(q['pos']):int(q['pos'])+int(q['size'])] for q in j['packets']]
def replace(b,old,new):
 b=bytearray(b);leaf=[b'moov',b'trak',b'mdia',b'minf',b'stbl'];m,ml=get_atom(b,0,len(b),[b'mdat']);t,tl=get_atom(b,0,len(b),leaf+[b'stsz']);c,cl=get_atom(b,0,len(b),leaf+[b'stco'])
 assert tl==20+4*len(old) and cl==20 and m<t and m<c
 assert struct.unpack_from('>III',b,t+8)==(0,0,len(old)) and struct.unpack_from('>III',b,c+8)==(0,1,m+8)
 assert b[m+8:m+ml]==b''.join(old)
 struct.pack_into('>'+('I'*len(new)),b,t+20,*(len(x) for x in new));struct.pack_into('>I',b,m,8+sum(map(len,new)));b[m+8:m+ml]=b''.join(new);return bytes(b)
cases=[];reject=0
with tempfile.TemporaryDirectory() as td:
 path=Path(td)/'frames.mov'
 for pix,wire,c in [('rgb24','rgb24',3),('rgba','argb',4)]:
  for w,h in [(8,4),(130,19),(600,33),(320,240)]:
   rng=random.Random(5900+w); source=bytearray(rng.randbytes(w*h*c));frames=[]
   for i in range(12):
    if i in (1,4,8):
     y=i%h
     for x in (0,1,w//2,w-1):
      j=(y*w+x)*c;source[j:j+c]=bytes((i*c+k for k in range(c)))
    elif i in (3,7):
     for y in range(1,h-1):
      j=(y*w+w//3)*c;source[j:j+c*2]=bytes([i]*c*2)
    elif i==10:
     j=(h-1)*w*c;source[j:]=rng.randbytes(w*c)
    frames.append(bytes(source))
   raw=b''.join(frames);cmd=[a.candidate,'qtrle-temporal-encode59',pix,str(w),str(h)]
   run([a.ffmpeg,'-y','-v','error','-f','rawvideo','-s',f'{w}x{h}','-pix_fmt',pix,'-i','pipe:','-c:v','qtrle','-g','8','-pix_fmt',wire,str(path)],raw)
   st,qs,old=probe(path);assert(st['codec_name'],st['pix_fmt'])==('qtrle',wire);assert [i for i,q in enumerate(qs) if 'K' in q['flags']]==[0,8]
   coded=run(cmd,raw);packets=split(coded);assert len(packets)==12
   assert all(p[4:6]==b'\0\0' for i,p in enumerate(packets) if i in (0,8))
   assert all(packets[i][4:6]==b'\0\x08' and len(packets[i])<len(packets[0]) for i in (1,3,4,7,10))
   assert all(packets[i]==b'\0\0\0\x07\0\0\0' for i in (2,5,6,9,11))
   path.write_bytes(replace(path.read_bytes(),old,packets))
   _,new_q,new_p=probe(path);assert new_p==packets and [i for i,q in enumerate(new_q) if 'K' in q['flags']]==[0,8]
   assert run([a.ffmpeg,'-v','error','-xerror','-i',str(path),'-pix_fmt',pix,'-f','rawvideo','pipe:'])==raw
   assert run([a.candidate,'qtrle-temporal-decode57',pix,str(w),str(h)],coded)==raw
   for invalid in [b'',raw[:-1],raw+b'\0']:
    run(cmd,invalid,False);reject+=1
   cases.append(dict(pixel=pix,width=w,height=h,frames=len(packets),repeat=5,partial=5,keys=2,raw_sha=sha(raw),packets_sha=sha(coded)))
for pix,w,h in [('gray',8,4),('rgb24',0,4),('rgb24',4097,4)]:
 run([a.candidate,'qtrle-temporal-encode59',pix,str(w),str(h)],b'',False);reject+=1
print(json.dumps(dict(profile='qtrle catalog rgb-argb-temporal E, fixed 8-frame GOP',cases=cases,positive=len(cases),reject_count=reject,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
