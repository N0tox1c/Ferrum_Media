from model import ff,fp,call
from pathlib import Path
import math,struct,random,zlib,hashlib,json
w=Path(__file__).parent;rust=w/'target/debug/fm-codec-fixture';H=lambda b:hashlib.sha256(b).hexdigest()
assert H(ff.read_bytes())=='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
assert H(fp.read_bytes())=='4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154'
def foot(b):return b+struct.pack('<I',zlib.crc32(b))
cases=[]
for i,(c,r,n,mode) in enumerate([(1,8000,1,'silent'),(2,44100,1,'edge'),(1,8000,2*(8000*256//245)+3,'sine'),(2,8000,2*(8000*256//245)+1,'noise'),(2,44100,44100*256//245+173,'edge'),(1,96000,127,'noise'),(2,96000,65536,'noise'),(1,44100,8192,'silent')]):
 rng=random.Random(i+48732)
 vals=[(rng.randrange(-32768,32768) if mode=='noise' else (32767 if (j+k)%5<2 else -32768 if (j+k)%5<4 else 0) if mode=='edge' else int(29441*math.sin(0.102*j+0.311*k)) if mode=='sine' else 0) for j in range(n) for k in range(c)]
 src=struct.pack('<%dh'%len(vals),*vals);f=w/f'ref-{i}.tta'
 call([ff,'-v','error','-y','-f','s16le','-ar',r,'-ac',c,'-i','pipe:0','-c:a','tta',f],src)
 blob=f.read_bytes();ps=json.loads(call([fp,'-v','error','-show_packets','-show_entries','packet=pts,size,pos,duration','-of','json',f]))['packets'];out=[];own=[]
 for p in ps:
  pos,size,pts,nf=(int(p[k]) for k in ['pos','size','pts','duration'])
  data=blob[pos:pos+size];expected=src[pts*c*2:(pts+nf)*c*2]
  actual=call([rust,'tta-decode',r,c,nf,pts],data)
  assert actual==expected,(i,r,c,n,'decode',pts)
  out.append(actual);own.append(call([rust,'tta-encode',r,c,pts],expected))
 assert b''.join(out)==src
 newfile=w/f'rust-{i}.tta'
 header=foot(b'TTA1'+struct.pack('<HHHII',1,c,16,r,n));table=foot(b''.join(struct.pack('<I',len(b)) for b in own))
 newfile.write_bytes(header+table+b''.join(own))
 restored=call([ff,'-v','error','-nostdin','-i',newfile,'-acodec','pcm_s16le','-f','s16le','pipe:1'])
 assert restored==src,(i,r,c,n,'encode')
 cases.append({'channels':c,'rate':r,'frames':n,'signal':mode,'packets':len(ps),'pcm_bytes':len(src),'pcm_sha':H(src),'native_tta_sha':H(newfile.read_bytes()),'reference_tta_sha':H(blob)})
 print(i,n,c,mode,len(ps),flush=True)
report={'scope':'native TTA1 PCM16 mono/stereo, independent full-file/seek table generator outside product; exact PCM both ways','driver_sha':H(rust.read_bytes()),'ffmpeg_sha':H(ff.read_bytes()),'ffprobe_sha':H(fp.read_bytes()),'result':'PASS','cases':cases}
(w/'catalog-cross.json').write_text(json.dumps(report,indent=2)); print('PASS',len(cases),'streams',sum(x['packets'] for x in cases),'frames',sum(x['pcm_bytes'] for x in cases),'PCM bytes each direction')
