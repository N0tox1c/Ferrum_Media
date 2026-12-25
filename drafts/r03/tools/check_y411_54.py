"""FFmpeg9.1 exact Y41P and CLJR on synthetic technical 4:1:1 surfaces."""
import argparse,hashlib,json,random,struct,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
def run(c,b=None,ok=True):
 r=subprocess.run(c,input=b,capture_output=True,timeout=60)
 if ok:assert not r.returncode,(c,r.stderr[:1000])
 else:assert r.returncode and not r.stdout,(c,r.returncode)
 return r.stdout
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
def avi(w,h,fmt,packet):
 tag={'y41p':b'Y41P','cljr':b'CLJR'}[fmt]
 def ck(t,b):return t+struct.pack('<I',len(b))+b+b'\0'*(len(b)%2)
 def ls(t,b):return ck(b'LIST',t+b)
 avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(packet),w,h,0,0,0,0)
 strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',tag,0,0,0,0,1,25,0,1,len(packet),0xffffffff,0,0,0,w,h)
 strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,12,tag,len(packet),0,0,0,0)
 return ck(b'RIFF',b'AVI '+ls(b'hdrl',ck(b'avih',avih)+ls(b'strl',ck(b'strh',strh)+ck(b'strf',strf)))+ls(b'movi',ck(b'00dc',packet)))
def cmd(action,fmt,w,h,pix='yuv411p'):return [a.candidate,'video-'+action,fmt,pix,str(w),str(h)]
common=[a.ffmpeg,'-nostdin','-v','error','-xerror']

cases=[];reject=[]
for fmt in ('y41p','cljr'):
 for w,h in [(8,1),(8,7),(16,2),(24,3),(64,3),(320,240),(1920,3)]:
  for pat in ('gradient','noise','ends'):
   n=w*h;r=random.Random(54000+w+h);raw=bytes((i*53+7)%256 if pat=='gradient' else [0,1,254,255][i%4] if pat=='ends' else r.randrange(256) for i in range(n*3//2))
   if fmt=='y41p':
    oracle_coded=run(common+['-f','rawvideo','-s',f'{w}x{h}','-pix_fmt','yuv411p','-i','pipe:','-frames:v','1','-c:v',fmt,'-f','rawvideo','pipe:'],raw)
    coded=run(cmd('encode',fmt,w,h),raw);assert coded==oracle_coded
   else:
    # Generate independent 5-bit luma / 6-bit chroma fields incl all codes.
    q=[x>>3 for x in raw[:n]];u=[x>>2 for x in raw[n:n+n//4]];v=[x>>2 for x in raw[n+n//4:]]
    coded=b''.join(struct.pack('>I',sum(q[4*i+k]<<(12+5*k) for k in range(4))|(u[i]<<6)|v[i]) for i in range(n//4))
    raw=bytes([(x<<3)|(x>>2) for x in q]+[x<<2 for x in u+v])
   env=avi(w,h,fmt,coded)
   probes=json.loads(run([a.ffprobe,'-v','error','-show_streams','-of','json','pipe:'],env))['streams'][0]
   assert (probes['codec_name'],probes['pix_fmt'],probes['width'],probes['height'])==(fmt,'yuv411p',w,h)
   assert run(common+['-i','pipe:','-frames:v','1','-pix_fmt','yuv411p','-f','rawvideo','pipe:'],env)==raw
   assert run(cmd('decode',fmt,w,h),coded)==raw
   cases.append(dict(codec=fmt,w=w,h=h,pattern=pat,packet_sha=sha(coded),raw_sha=sha(raw)))
   for reason,b in [('truncated',coded[:-1]),('trailing',coded+b'\0')]:
    run(cmd('decode',fmt,w,h),b,False);reject.append([fmt,w,h,pat,reason])
   if fmt=='y41p':
    run(cmd('encode',fmt,w,h),raw[:-1],False);reject.append([fmt,w,h,pat,'source truncated'])
 for w,h,pix in [(1,4,'yuv411p'),(0,1,'yuv411p'),(4097,1,'yuv411p'),(8,1,'yuv444p')]:
  run(cmd('decode',fmt,w,h,pix),b'',False);reject.append([fmt,w,h,pix])
# CLJR can also carry exactly four pixels; exercise every lane code in a
# deterministic frame with known sample reconstruction.
w,h=256,1;n=w*h;q=[i%32 for i in range(n)];u=list(range(64));v=u[::-1]
coded=b''.join(struct.pack('>I',sum(q[4*i+k]<<(12+5*k) for k in range(4))|(u[i]<<6)|v[i]) for i in range(n//4))
raw=bytes([(x<<3)|(x>>2) for x in q]+[x<<2 for x in u+v])
assert run(common+['-i','pipe:','-frames:v','1','-pix_fmt','yuv411p','-f','rawvideo','pipe:'],avi(w,h,'cljr',coded))==raw==run(cmd('decode','cljr',w,h),coded)
cases.append(dict(codec='cljr',w=w,h=h,pattern='all codes',packet_sha=sha(coded),raw_sha=sha(raw)))
run(cmd('encode','cljr',3,1),bytes(5),False);reject.append(['cljr','unaligned encoder geometry'])
print(json.dumps(dict(profile='Y41P D/E bottom-up exact and CLJR D only quantized 4:1:1, canonical native YUV411P8',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,positive=len(cases),reject_count=len(reject),cases=cases,rejected=reject),indent=2))
