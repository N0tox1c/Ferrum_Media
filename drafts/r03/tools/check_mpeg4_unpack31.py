"""Actual coded MPEG4 P+B packet repacking into raw AVI chunks, FFmpeg9.1 oracle."""
import argparse,hashlib,json,pathlib,subprocess,tempfile,struct
a=argparse.ArgumentParser()
for k in ('ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha','candidate','candidate-sha'):a.add_argument('--'+k,required=True)
a=a.parse_args();ff=a.ffmpeg;fp=a.ffprobe;fm=a.candidate
def sha(x):return hashlib.sha256(x).hexdigest()
for k in ('ffmpeg','ffprobe','candidate'):
 assert sha(pathlib.Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,b=b''):return subprocess.run(cmd,input=b,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True,timeout=60).stdout
def read_packets(p):
 j=json.loads(run([fp,'-v','error','-show_packets','-show_data','-of','json',str(p)]))['packets']
 return [bytes.fromhex(''.join(i.split(':',1)[1].split('  ')[0].strip().replace(' ','') for i in x['data'].strip().splitlines())) for x in j]
def records(rows):return b''.join(struct.pack('<I',len(x))+x for x in rows)
def packed_avi(src,dst,rows):
 b=src.read_bytes();i=b.find(b'movi');assert i>8 and b[i-8:i-4]==b'LIST'
 chunks=b''.join(b'00dc'+struct.pack('<I',len(x))+x+b'\0'*(len(x)%2) for x in rows)
 out=bytearray(b[:i-8]+b'LIST'+struct.pack('<I',4+len(chunks))+b'movi'+chunks);struct.pack_into('<I',out,4,len(out)-8);dst.write_bytes(out)
cases=[];rejected=[]
with tempfile.TemporaryDirectory() as d:
 d=pathlib.Path(d);s=d/'s.avi';t=d/'t.avi';u=d/'u.avi';dummy=b'\0\0\1\xb6\x50\x40'
 for wh in ('64x48','96x80','128x96'):
  for q in (3,8):
   run([ff,'-v','error','-f','lavfi','-i','testsrc2=s='+wh+':r=25','-frames:v','8','-c:v','mpeg4','-bf','1','-g','12','-q:v',str(q),'-f','avi','-y',str(s)])
   orig=read_packets(s);assert len(orig)==8
   rows=[orig[0]]
   for i in (1,3,5):
    assert orig[i][4]>>6==1 and orig[i+1][4]>>6==2
    rows.extend([orig[i]+orig[i+1],dummy])
   rows.append(orig[-1])
   packed_avi(s,t,rows);assert read_packets(t)==rows
   run([ff,'-v','error','-i',str(t),'-c','copy','-bsf:v','mpeg4_unpack_bframes','-f','avi','-y',str(u)])
   ref=read_packets(u);assert ref==orig
   output=run([fm,'mpeg4-unpack-b'],records(rows));assert output==records(ref)
   cases.append(dict(shape=wh,q=q,packets=len(ref),unpacked_b=3,bytes=sum(map(len,ref)),sha=sha(output)))
 for b,why in [(records([rows[1],rows[2]]),'missing_i'),(records(rows[:2]),'pending_eof'),(records([rows[0],rows[1],rows[1]]),'missing_dummy'),(records([rows[0],rows[1],dummy[:-1]+b'\x41']),'bad_dummy'),(records([rows[0],rows[1]+orig[2]]),'multiple_b'),(b'\x01\0\0','truncated')]:
  r=subprocess.run([fm,'mpeg4-unpack-b'],input=b,capture_output=True,timeout=10);assert r.returncode and not r.stdout;rejected.append(why)
 print(json.dumps(dict(passed=len(cases),cases=cases,rejected=rejected)))
