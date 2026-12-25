#!/usr/bin/env python3
"""FFmpeg9.1 progressive 4:4:4 alpha16 cross-read; wire alpha exact natively.
FFmpeg decodes to 10-bit YUVA, so color is compared after normalization x64,
alpha is compared in normalized 10-bit opacity units (not as 16-bit exact oracle).
"""
import argparse,hashlib,json,math,struct,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser(description=__doc__)
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
def run(c,b=b'',ok=True):
 r=subprocess.run(list(map(str,c)),input=b,capture_output=True,timeout=240)
 if ok:assert r.returncode==0,(c,r.stderr.decode(errors='replace'))
 else:assert r.returncode>0 and not r.stdout,(c,r.returncode)
 return r.stdout
for b,n in ((a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')):assert run([b,'-version']).startswith((n+' version 9.1 ').encode())
def samples(b):return [v[0]for v in struct.iter_unpack('<H',b)]
def metric(a,b):
 assert len(a)==len(b) and a
 e=[abs(i-j*64)for i,j in zip(samples(a),samples(b))]
 return max(e),math.sqrt(sum(i*i for i in e)/len(e))
def alpha_metric(a,b):
 assert len(a)==len(b) and a
 return max(abs(i*1023/65535-j)for i,j in zip(samples(a),samples(b)))
def independent_decode(b,w,h,check=False):
 with tempfile.TemporaryDirectory() as td:
  f=Path(td)/'sample.icpf';f.write_bytes(b)
  if check:
   m=json.loads(run([a.ffprobe,'-v','error','-f','image2','-pattern_type','none','-c:v','prores','-i',f,'-show_streams','-show_frames','-of','json']));s,=m['streams'];fr,=m['frames']
   assert (s['codec_name'],s['width'],s['height'],s['pix_fmt'])==('prores',w,h,'yuva444p10le') and fr['key_frame']==1 and fr['pict_type']=='I' and fr['color_range']=='tv'
  return run([a.ffmpeg,'-v','error','-xerror','-f','image2','-pattern_type','none','-c:v','prores','-i',f,'-frames:v',1,'-pix_fmt','yuva444p10le','-c:v','rawvideo','-threads',1,'-f','rawvideo','-'])
def independent_encode(w,h,raw,mode='4',bits=16):
 return run([a.ffmpeg,'-v','error','-f','rawvideo','-pix_fmt','yuva444p10le','-s',f'{w}x{h}','-r',25,'-i','-','-frames:v',1,'-c:v','prores_ks','-profile:v',mode,'-alpha_bits',bits,'-threads',1,'-f','image2pipe','-'],raw)
cases=[];rejected=[]
for w,h,k,level in [(16,16,'flat','4'),(48,32,'edges','4'),(64,48,'gradient','5'),(128,96,'edges','4'),(320,240,'gradient','4'),(1280,720,'smooth','4')]:
 if k=='flat':value=lambda x,y,c: 128+c*215
 elif k=='edges':value=lambda x,y,c:96+c*37+((x//7+y//5)%2)*730
 elif k=='smooth':value=lambda x,y,c:64+c*60+(x//3+y//3)%650
 else:value=lambda x,y,c:64+(x*7+y*5+c*83)%860
 alpha=lambda x,y:(0,65535,1,65534,(x*1737+y*833)%65536,32768)[(x//5+y//7)%6]
 n=w*h*2;raw=b''.join(struct.pack('<H',value(x,y,c)*64+(x+y)%64 if c<3 else alpha(x,y))for c in range(4)for y in range(h)for x in range(w));raw10=b''.join(struct.pack('<H',v>>6)for v in samples(raw))
 enc=[a.candidate,'prores-alpha-encode49',w,h];dec=[a.candidate,'prores-alpha-decode49',w,h]
 native=run(enc,raw);assert native[4:8]==b'icpf' and struct.unpack_from('>I',native)[0]==len(native) and native[25]&15==2
 ref=independent_decode(native,w,h,True);assert len(ref)==len(raw)==w*h*8
 mirror=run(dec,native);assert len(mirror)==len(raw) and mirror[3*n:]==raw[3*n:],'16-bit coded alpha must be exactly reversible'
 assert any(v&63 for v in samples(mirror[:3*n])), '16-bit native reconstruction surface lost low bits'
 peak,rms=metric(raw[:3*n],ref[:3*n]);cp,cr=metric(mirror[:3*n],ref[:3*n]);ap=alpha_metric(mirror[3*n:],ref[3*n:]);assert peak<=256 and rms<=64 and cp<=64 and cr<=32 and ap<=1.0,(w,h,k,peak,rms,cp,cr,ap)
 upstream=independent_encode(w,h,raw10,level);upref=independent_decode(upstream,w,h,True);upnative=run(dec,upstream);assert len(upnative)==len(raw)
 up,ur=metric(upnative[:3*n],upref[:3*n]);ua=alpha_metric(upnative[3*n:],upref[3*n:]);assert up<=64 and ur<=32 and ua<=1,(w,h,k,up,ur,ua)
 # Actual independent input 10-bit opacity and 16-bit coded expansion.
 assert max(abs(x*65535/1023-y)for x,y in zip(samples(raw10[3*n:]),samples(upnative[3*n:])))<=1
 cases.append(dict(shape=[w,h],source=k,ref_profile=level,raw_bytes=len(raw),alpha_samples=w*h,native_packet=len(native),oracle_packet=len(upstream),source_peak=peak,source_rms=rms,native_cross_peak=cp,native_cross_rms=cr,oracle_cross_peak=up,oracle_cross_rms=ur,native_alpha_peak_10bit=ap,oracle_alpha_peak_10bit=ua,native_alpha_exact=True,native_sha256=sha(native),ref_sha256=sha(upstream)))
w=h=32;n=w*h*2;raw=struct.pack('<H',32768)*(w*h*4);enc=[a.candidate,'prores-alpha-encode49',w,h];dec=[a.candidate,'prores-alpha-decode49',w,h];pkt=run(enc,raw)
# Insert an extra byte within last alpha substream and repair frame/picture/slice extents.
# This is not a simple outer-length malformed case; strict alpha accounting must reject it.
mut=bytearray(pkt);pic=8+int.from_bytes(mut[8:10],'big');table=pic+8;last=table+2 # 32x32 -> two slices, each a full row.
struct.pack_into('>H',mut,last,struct.unpack_from('>H',mut,last)[0]+1);struct.pack_into('>I',mut,pic+1,struct.unpack_from('>I',mut,pic+1)[0]+1);struct.pack_into('>I',mut,0,len(mut)+1);mut.append(0)
raw10=b''.join(struct.pack('<H',v>>6)for v in samples(raw));alpha8=independent_encode(w,h,raw10,bits=8);noalpha=independent_encode(w,h,raw10,bits=0)
for label,b,c in [('truncated',pkt[:-1],dec),('trailing',pkt+b'\0',dec),('concatenated',pkt+pkt,dec),('raw-marker',pkt[:4]+b'aprh'+pkt[8:],dec),('wrong-shape',pkt,[a.candidate,'prores-alpha-decode49',64,32]),('interlaced-bit',pkt[:20]+bytes([pkt[20]|4])+pkt[21:],dec),('8-bit-alpha',alpha8,dec),('no-alpha',noalpha,dec),('extra-alpha-byte',bytes(mut),dec),('short-source',raw[:-2],enc),('oversize',raw,[a.candidate,'prores-alpha-encode49',1936,32]),('unaligned',raw,[a.candidate,'prores-alpha-encode49',33,32])]:
 run(c,b,False);rejected.append(label)
print(json.dumps(dict(profile='ProRes progressive 4444 raw packets, 16-bit coded alpha and YUVA16 native surface, fixed QI2 encode',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases,rejected=rejected)))
