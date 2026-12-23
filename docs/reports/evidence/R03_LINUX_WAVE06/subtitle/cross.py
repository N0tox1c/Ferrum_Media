import os,subprocess,tempfile,hashlib,sys,json,struct
from pathlib import Path
FF,FP,EXE,MODE=map(str,sys.argv[1:]); ff=Path(FF);fp=Path(FP);exe=Path(EXE)
need=lambda b,m:None if b else (_ for _ in ()).throw(ValueError(m))
sha=lambda b:hashlib.sha256(b).hexdigest()
def run(cmd,data=None):return subprocess.run(list(map(str,cmd)),input=data,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True,timeout=10).stdout
assert sha(ff.read_bytes())=="fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651"
assert sha(fp.read_bytes())=="4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154"
timed=[(125,1625,"Тест — café\n雪 на второй строке"),(2000,333,"Первый 🟢"),(2666,1400,"e\u0301 ≠ é"),(4066,500,"x"*255)]
def timecode(t,sep): return f'{t//3600000:02d}:{t//60000%60:02d}:{t//1000%60:02d}{sep}{t%1000:03d}'
def wrap(codec,rows):
 out='WEBVTT\n\n' if codec=='webvtt' else ''
 for i,(p,d,t) in enumerate(rows):
  sep='.' if codec=='webvtt' else ','
  out+=(str(i+1)+'\n' if codec=='subrip' else '')+timecode(p,sep)+' --> '+timecode(p+d,sep)+'\n'+t+'\n\n'
 return out.encode()
def actual(codec,dir,p,d,raw):
 action='subtitle-'+dir if MODE=='main' else dir
 return run([exe,action,codec,p,d],raw)
def probe(path):
 j=json.loads(run([fp,'-v','error','-select_streams','s:0','-show_packets','-show_streams','-show_data','-of','json',path]))
 assert j['streams'][0]['time_base']=='1/1000'
 rows=[]
 for packet in j['packets']:
  raw=b''.join(bytes.fromhex(line.split(': ',1)[1][:39]) for line in packet['data'].splitlines() if ': ' in line)
  assert len(raw)==int(packet['size']) and int(packet['pts'])==int(packet['dts'])
  rows.append((int(packet['pts']),int(packet['duration']),raw.decode()))
 return rows
def trans(src,dst,codec):
 run([ff,'-v','error','-i',src,'-map','0:s:0','-c:s',codec,'-y',dst])
with tempfile.TemporaryDirectory() as dp:
 root=Path(dp); rows_out=[]
 for codec,ext,other,outext in [('webvtt','vtt','subrip','srt'),('subrip','srt','webvtt','vtt')]:
  initial=root/('original.'+outext);initial.write_bytes(wrap(other,timed))
  generated=root/('generated.'+ext);trans(initial,generated,codec)
  refrows=probe(generated);assert refrows==timed
  for p,d,t in refrows:
   assert actual(codec,'decode',p,d,t.encode())==t.encode()
  native=[(p,d,actual(codec,'encode',p,d,t.encode()).decode()) for p,d,t in timed]
  vp=root/('native.'+ext);vp.write_bytes(wrap(codec,native));roundtrip=root/('roundtrip.'+outext)
  trans(vp,roundtrip,other); assert probe(roundtrip)==timed
  rows_out.append({'codec':codec,'cue_count':len(refrows),'directions':2,'input_utf8_bytes':sum(len(t.encode()) for _,_,t in timed),'rows':[[p,d,sha(t.encode())] for p,d,t in timed]})
 ent=[(0,125,"A &amp; B &lt; C &gt; D"),(125,1000,"a &amp;lt; b")]
 want=[(0,125,"A & B < C > D"),(125,1000,"a &lt; b")]
 for (p,d,t),(p2,d2,w) in zip(ent,want):
  assert actual('webvtt','encode',p,d,w.encode())==t.encode() and actual('webvtt','decode',p,d,t.encode())==w.encode()
 source=root/'entity.vtt';source.write_bytes(wrap('webvtt',ent))
 dest=root/'entity.srt';trans(source,dest,'subrip');assert probe(dest)==want
 print(json.dumps({'ffmpeg':sha(ff.read_bytes()),'ffprobe':sha(fp.read_bytes()),'candidate':sha(exe.read_bytes()),'mode':MODE,'plain_bidirectional':rows_out,'entity_bidirectional':len(ent),'profile':'nonempty plain UTF-8 demuxed payload, ms timing. No demuxer/rendering/styles'},indent=2))
