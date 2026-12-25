"""FFmpeg9.1 exact progressive Matrox M101 8/10bit packed video native D."""
import argparse,hashlib,json,random,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for v in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+v,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
def run(cmd,b=b'',reject=False):
 r=subprocess.run(cmd,input=b,capture_output=True,timeout=60)
 assert ((r.returncode!=0 and not r.stdout) if reject else r.returncode==0),(cmd,r.stderr[:450])
 return r.stdout
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
for v,t in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((t+' version 9.1 ').encode())
def avi(w,h,p,extra):
 def ck(t,b):return t+struct.pack('<I',len(b))+b+b'\0'*(len(b)%2)
 def ls(t,b):return ck(b'LIST',t+b)
 tag=b'M101';avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(p),w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',tag,0,0,0,0,1,25,0,1,len(p),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40+len(extra),w,h,1,16,tag,0,0,0,0,0)+extra
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',p)))
def fixture(w,h,bits,pad,pattern):
 r=random.Random(w*h*bits+pad);n=w*h;limit=1<<bits
 # Independently generate each canonical plane, then pack the wire.
 samples=[(i*73+11)%limit if pattern=='ramp' else r.randrange(limit) if pattern=='noise' else [0,1,limit-2,limit-1][i%4] for i in range(2*n)]
 y,u,v=samples[:n],samples[n:n+n//2],samples[n+n//2:]
 rows=[]
 for j in range(h):
  pairs=[]
  for x in range(w//2):pairs.extend([y[j*w+2*x],u[j*w//2+x],y[j*w+2*x+1],v[j*w//2+x]])
  if bits==8:row=bytes(pairs)
  else:
   row=bytearray()
   for i in range(0,len(pairs),32):
    b=pairs[i:i+32];b+= [limit-1]*(32-len(b))
    row.extend(x>>2 for x in b);row.extend(sum((z&3)<<(2*k) for k,z in enumerate(b[j:j+4]))for j in range(0,32,4))
   row=bytes(row)
  rows.append(row+bytes([0xa9])*pad)
 stride=len(rows[0]);extra=struct.pack('<6I',0,0,bits,3,0,stride)
 raw=bytes(samples) if bits==8 else struct.pack('<%dH'%(2*n),*samples)
 return extra,b''.join(rows),raw
cases=[];reject=0
for w,h in [(2,1),(14,3),(16,2),(18,5),(30,7),(34,11),(720,480)]:
 for bits in (8,10):
  pix='yuv422p' if bits==8 else 'yuv422p10le'
  for pad in (0,7):
   for pat in ('ramp','noise','ends'):
    extra,pkt,expected=fixture(w,h,bits,pad,pat);env=avi(w,h,pkt,extra)
    meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-show_entries','packet=data_hash:stream=codec_name,width,height,pix_fmt,extradata_size','-show_data_hash','SHA256','-of','json','pipe:'],env))
    st=meta['streams'][0]
    assert (st['codec_name'],st['width'],st['height'],st['pix_fmt'],st['extradata_size'])==('m101',w,h,'yuyv422' if bits==8 else pix,24) and meta['packets'][0]['data_hash']=='SHA256:'+sha(pkt)
    raw=run([a.ffmpeg,'-v','error','-xerror','-i','pipe:','-frames:v','1','-pix_fmt',pix,'-f','rawvideo','pipe:'],env)
    assert raw==expected
    cmd=[a.candidate,'m101-decode77',pix,str(w),str(h),extra.hex()]
    assert run(cmd,pkt)==raw
    for bad in [pkt[:-1],pkt+b'0']:
     run(cmd,bad,True);reject+=1
    for bad in [extra[:12]+struct.pack('<I',1)+extra[16:],extra[:20]+struct.pack('<I',1),extra[:8]+struct.pack('<I',12)+extra[12:]]:
     run(cmd[:-1]+[bad.hex()],pkt,True);reject+=1
    run([a.candidate,'video-decode','m101',pix,str(w),str(h)],pkt,True);reject+=1
    cases.append(dict(w=w,h=h,bits=bits,pad=pad,pat=pat,packet=sha(pkt),raw=sha(raw)))
print(json.dumps(dict(profile='Matrox M101 progressive 8bit YUYV /10bit split lane 16pixel groups -> tight planar YUV422, explicit canonical 24byte descriptor, positive stride, no field reorder',positive=len(cases),reject_count=reject,cases=cases,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
