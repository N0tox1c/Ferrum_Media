import os,subprocess,tempfile,hashlib,sys,json
from pathlib import Path
FF,FP,EXE,MODE=sys.argv[1:];sha=lambda b:hashlib.sha256(b).hexdigest()
assert sha(Path(FF).read_bytes())=='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
assert sha(Path(FP).read_bytes())=='4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154'
def run(cmd,data=None):return subprocess.run(list(map(str,cmd)),input=data,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True,timeout=10).stdout
def readhex(text):return b''.join(bytes.fromhex(t.split(': ',1)[1][:39]) for t in text.splitlines() if ': ' in t)
def probe(path):return json.loads(run([FP,'-v','error','-select_streams','s:0','-show_packets','-show_streams','-show_data','-of','json',path]))
def trans(src,dst,codec):run([FF,'-v','error','-i',src,'-map','0:s:0','-c:s',codec,'-y',dst])
def native(dir,p,d,data):return run([EXE,('subtitle-'+dir if MODE=='main' else dir),'mov_text',p,d],data)
with tempfile.TemporaryDirectory() as dp:
 root=Path(dp);src=root/'source.srt';mp4=root/'source.mp4'
 src.write_text('1\n00:00:00,125 --> 00:00:01,750\nOne — café\n雪 line two\n\n2\n00:00:02,000 --> 00:00:03,000\nДва 123\n\n',encoding='utf8')
 trans(src,mp4,'mov_text');j=probe(mp4);orig=bytearray(mp4.read_bytes())
 s=j['streams'][0];assert s['codec_name']=='mov_text' and s['time_base']=='1/1000000';extra=readhex(s['extradata'])
 assert extra.hex().startswith('0000000001ff000000ff00000000000000000000000000010010ffffffff00000012667461620001000105417269616c') and extra[52:56]==b'btrt' and len(extra)==68
 wants=[];records=[]
 for pp in j['packets']:
  p,d=pp['pts']//1000,pp['duration']//1000;assert pp['pts']==p*1000 and pp['duration']==d*1000
  b=readhex(pp['data']);pos=int(pp['pos']);assert orig[pos:pos+len(b)]==b
  decoded=native('decode',p,d,b);assert decoded==b[2:] and int.from_bytes(b[:2],'big')==len(decoded)
  if not decoded:records.append(dict(clear=True,p=p,d=d));continue
  # Different text, same length --> same MP4 packet offsets and timing.
  modified=decoded.replace(b'One',b'Two').replace(b'123',b'456');assert modified!=decoded
  encoded=native('encode',p,d,modified);assert len(encoded)==len(b)
  orig[pos:pos+len(b)]=encoded;wants.append((p,d,modified));records.append(dict(clear=False,p=p,d=d,original_sha=sha(decoded),replacement_sha=sha(modified)))
 actualmp=root/'ferrum.mp4';actualmp.write_bytes(orig)
 dst=root/'s.srt';trans(actualmp,dst,'subrip');out=probe(dst);assert out['streams'][0]['time_base']=='1/1000'
 assert [(x['pts'],x['duration'],readhex(x['data'])) for x in out['packets']]==wants
 assert len(wants)==2 and len(records)==4
 print(json.dumps({'candidate':sha(Path(EXE).read_bytes()),'mode':MODE,'tx3g_reference_extradata_sha':sha(extra),'records':records},indent=2))
