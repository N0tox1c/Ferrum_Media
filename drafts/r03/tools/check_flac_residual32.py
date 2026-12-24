"""FLAC empty first residual partition, a bounded FFmpeg interoperability exception.
RFC 9639 §9.2.7 strictly requires samples/partition > predictor order; the
pinned reference encoder can emit equality and reference decode accepts it.
"""
import argparse,hashlib,json,struct,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert hashlib.sha256(Path(v).read_bytes()).hexdigest()==h
def run(cmd,data=None):return subprocess.check_output(cmd,input=data)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
def crc16(x):
 r=0
 for b in x:
  r^=b<<8
  for _ in range(8):r=((r<<1)^(0x8005 if r&0x8000 else 0))&65535
 return r
def put_bits(x,pos,width,val):
 y=bytearray(x)
 for i in range(width):
  bit=(val>>(width-i-1))&1;idx=(pos+i)//8;mask=1<<(7-(pos+i)%8);y[idx]=(y[idx]&~mask)|(mask if bit else 0)
 return bytes(y)
def geometry(frame,width,n):
 # This checker uses first fixed-block packet (frame number zero, header
 # 6 bytes, standard sample-rate code, block size code 10 => 1024 samples).
 assert frame[:2]==b'\xff\xf8' and frame[2]>>4==10 and frame[2]&15 in range(1,12) and frame[4]==0 and n==1024
 i=6*8
 def take(n):
  nonlocal i
  v=0
  for _ in range(n):v=(v<<1)|((frame[i//8]>>(7-i%8))&1);i+=1
  return v
 assert take(1)==0;ty=take(6);assert take(1)==0 and ty>=32
 order=ty-31;bits=width+int(frame[3]>>4==9);i+=order*bits
 precision=take(4)+1;shift=take(5);i+=order*precision;method=take(2);pos=i;partition=take(4);per=n>>partition
 return dict(predictor_order=order,precision=precision,shift=shift,rice_method=method,partition_order=partition,per_partition=per,first_residual_count=per-order,partition_bit_offset=pos)
def decode_cmd(w,rate,ch,n,pts):return [a.candidate,('flac-decode' if w==16 else f'flac{w}-decode'),str(rate),str(ch),str(n),str(pts)]
results=[];rejected=[]
with tempfile.TemporaryDirectory() as td:
 for mode in ('prior-default','forced-equality','strict-positive'):
  for w,ch in ([(24,1)] if mode=='prior-default' else [(w,ch)for w in (16,24,32)for ch in (1,2)]):
   rate=44100;n=10000;input_fmt='s16le' if w==16 else 's32le';code='h' if w==16 else 'i';shift=0 if w==16 else 32-w;values=[((i*73+7919*c+((i%17)*31))%(1<<w))-(1<<(w-1)) for i in range(n)for c in range(ch)];source=struct.pack('<'+code*len(values),*(v<<shift for v in values));lane=w//8;raw=b''.join((v&((1<<w)-1)).to_bytes(lane,'little')for v in values)
   options=[] if mode=='prior-default' else ['-min_prediction_order','8','-max_prediction_order','8','-min_partition_order',str(7 if mode=='forced-equality' else 6),'-max_partition_order',str(7 if mode=='forced-equality' else 6)]
   f=Path(td)/'coded.flac';coded=run([a.ffmpeg,'-v','error','-f',input_fmt,'-ar',str(rate),'-ac',str(ch),'-i','-','-bits_per_raw_sample',str(w),'-c:a','flac','-frame_size','1024','-strict','-2',*options,'-f','flac','-'],source);f.write_bytes(coded);info=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-of','json',str(f)]));s=info['streams'][0];assert int(s['bits_per_raw_sample'])==w and s['channels']==ch and int(s['sample_rate'])==rate
   ref=run([a.ffmpeg,'-v','error','-i',str(f),'-c:a',f'pcm_s{w}le','-f',f's{w}le','-']);assert ref==raw
   pcm=bytearray();pts=0;first=None;geom=None
   for q in info['packets']:
    offset,size,t,d=map(int,(q['pos'],q['size'],q['pts'],q['duration']));part=coded[offset:offset+size];assert t==pts and len(part)==size
    if first is None:
     first=part;geom=geometry(part,w,d)
     assert geom['predictor_order']==8 and geom['first_residual_count']==(8 if mode=='strict-positive' else 0),(mode,w,ch,geom)
     if mode=='prior-default':assert hashlib.sha256(first).hexdigest()=='e5977ebfa9d566006c6abfe51aa768136e31636c9498e49134baeab7f980e6ff'
    pcm.extend(run(decode_cmd(w,rate,ch,d,t),part));pts+=d
   assert pts==n and pcm==ref,(mode,w,ch)
   results.append(dict(mode=mode,width=w,channels=ch,rate=rate,frames=n,packets=len(info['packets']),first_frame_sha256=hashlib.sha256(first).hexdigest(),geometry=geom,pcm_sha256=hashlib.sha256(pcm).hexdigest()))
   if mode=='forced-equality':
    # CRC remains valid, but per becomes 4 < order 8. This must not reach residual iteration.
    edited=put_bits(first[:-2],geom['partition_bit_offset'],4,8);invalid=edited+crc16(edited).to_bytes(2,'big');cmd=decode_cmd(w,rate,ch,1024,0)
    for why,bad_packet in [('negative-first-count',invalid),('bad-crc',first[:-1]+bytes([first[-1]^1])),('truncated',first[:-2])]:
     q=subprocess.run(cmd,input=bad_packet,capture_output=True);assert q.returncode and not q.stdout,(why,w,ch)
     if why=='negative-first-count':assert b'geometry' in q.stderr,(w,ch,q.stderr)
     rejected.append(dict(width=w,channels=ch,why=why))
print(json.dumps(dict(profile='FFmpeg interoperability exception: empty first residual partition',rfc9639_conforming_equality=False,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=results,rejected=rejected)))
