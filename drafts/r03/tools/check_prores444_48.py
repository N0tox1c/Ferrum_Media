#!/usr/bin/env python3
"""Independent FFmpeg9.1 ProRes progressive 444 12-bit raw packet D/E."""
import argparse,hashlib,json,math,struct,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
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
 e=[abs(i-j)for i,j in zip(samples(a),samples(b))]
 return max(e),math.sqrt(sum(i*i for i in e)/len(e))
def independent_decode(b):
 with tempfile.TemporaryDirectory() as td:
  f=Path(td)/'sample.icpf';f.write_bytes(b)
  r=run([a.ffmpeg,'-v','error','-xerror','-f','image2','-pattern_type','none','-c:v','prores','-i',f,'-frames:v',1,'-pix_fmt','yuv444p10le','-c:v','rawvideo','-threads',1,'-f','rawvideo','-'])
  return b''.join(struct.pack('<H',x<<2) for x in samples(r))
def independent_encode(w,h,raw,mode='4'):
 # FFmpeg 9.1 decodes this bitstream to 10-bit; normalize that surface by x4.
 raw=b''.join(struct.pack('<H',x>>2) for x in samples(raw))
 return run([a.ffmpeg,'-v','error','-f','rawvideo','-pix_fmt','yuv444p10le','-s',f'{w}x{h}','-r',25,'-i','-','-frames:v',1,'-c:v','prores_ks','-profile:v',mode,'-threads',1,'-f','image2pipe','-'],raw)
cases=[];rejected=[]
for w,h,k,level in [(16,16,'flat','4'),(48,32,'edges','4'),(64,48,'gradient','5'),(128,96,'edges','4'),(320,240,'gradient','4'),(1280,720,'smooth','4')]:
 if k=='flat':value=lambda x,y,c: 128+c*215
 elif k=='edges':value=lambda x,y,c:96+c*37+((x//7+y//5)%2)*730
 elif k=='smooth':value=lambda x,y,c:64+c*60+(x//3+y//3)%650
 else:value=lambda x,y,c:64+(x*7+y*5+c*83)%860
 raw=b''.join(struct.pack('<H',value(x,y,c)*4+(x+y)%4)for c,pw in enumerate([w,w,w])for y in range(h)for x in range(pw))
 enc=[a.candidate,'prores444-encode48',w,h];dec=[a.candidate,'prores444-decode48',w,h]
 native=run(enc,raw);assert native[4:8]==b'icpf' and struct.unpack_from('>I',native)[0]==len(native)
 with tempfile.TemporaryDirectory() as td:
  f=Path(td)/'sample.icpf';f.write_bytes(native)
  meta=json.loads(run([a.ffprobe,'-v','error','-f','image2','-pattern_type','none','-c:v','prores','-i',f,'-show_streams','-show_frames','-of','json']))
 s,=meta['streams'];f,=meta['frames']
 assert (s['codec_name'],s['width'],s['height'],s['pix_fmt'])==('prores',w,h,'yuv444p10le') and f['key_frame']==1 and f['pict_type']=='I' and f['color_range']=='tv' and f.get('color_space','unknown')=='unknown'
 ref=independent_decode(native);assert len(ref)==len(raw)==w*h*6 and any(x>1023 for x in samples(ref))
 native_mirror=run(dec,native);assert any(x&3 for x in samples(native_mirror)), 'no actual 12-bit native precision';peak,rms=metric(raw,ref);cross_peak,cross_rms=metric(native_mirror,ref)
 assert peak<=128 and rms<=24 and cross_peak<=8 and cross_rms<=3,(w,h,k,peak,rms,cross_peak,cross_rms)
 upstream=independent_encode(w,h,raw,level);upref=independent_decode(upstream);upnative=run(dec,upstream);up_peak,up_rms=metric(upnative,upref)
 assert up_peak<=8 and up_rms<=3,(w,h,k,level,up_peak,up_rms)
 cases.append(dict(shape=[w,h],source=k,ref_profile=level,raw_bytes=len(raw),native_packet=len(native),oracle_packet=len(upstream),source_peak=peak,source_rms=rms,native_cross_peak=cross_peak,native_cross_rms=cross_rms,oracle_cross_peak=up_peak,oracle_cross_rms=up_rms,native_sha256=sha(native),ref_sha256=sha(upstream)))
# Use a small actual independent encoder packet for corrupt/mismatched samples.
w=h=32;raw=struct.pack('<H',512)*(w*h*3);enc=[a.candidate,'prores444-encode48',w,h];dec=[a.candidate,'prores444-decode48',w,h];pkt=run(enc,raw)
for label,b,c in [('truncated',pkt[:-1],dec),('trailing',pkt+b'\0',dec),('concatenated',pkt+pkt,dec),('raw-marker',pkt[:4]+b'aprh'+pkt[8:],dec),('wrong-shape',pkt,[a.candidate,'prores444-decode48',64,32]),('interlaced-bit',pkt[:20]+bytes([pkt[20]|4])+pkt[21:],dec),('alpha-bit',pkt[:25]+b'\1'+pkt[26:],dec),('high-bits',b'\0\x10'+raw[2:],enc),('short-source',raw[:-2],enc),('oversize',raw,[a.candidate,'prores444-encode48',1922,32]),('wrong-extent',raw,[a.candidate,'prores444-encode48',33,32])]:
 run(c,b,False);rejected.append(label)
print(json.dumps(dict(profile='ProRes progressive 444 12-bit LE raw packet, fixed QI2 encode',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases,rejected=rejected)))
