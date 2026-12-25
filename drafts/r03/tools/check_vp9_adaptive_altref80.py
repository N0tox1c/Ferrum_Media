#!/usr/bin/env python3
"""Adaptive VP9 group8 ALTREF with temporal prefilter, GOP16 renewal and exact oracle cross-decode."""
import argparse,hashlib,json,math,struct,subprocess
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
def split(d):
 m=d[-1]
 if m&224!=192:return [d]
 n=(m&7)+1;mag=((m>>3)&3)+1;ix=2+n*mag
 if len(d)<ix or d[-ix]!=m:return [d]
 sizes=[int.from_bytes(d[-ix+1+i*mag:-ix+1+(i+1)*mag],'little')for i in range(n)]
 assert sum(sizes)==len(d)-ix and min(sizes)>0
 off=0;out=[]
 for k in sizes:out.append(d[off:off+k]);off+=k
 return out
cases=[];rejected=[]
filtered_change=0
for w,h,n,amps in [(16,16,8,[0]),(32,32,8,[12]),(32,32,9,[7,12]),(64,48,10,[8,0]),(64,64,15,[12,0]),(96,64,16,[0,12]),(64,48,17,[12,7,12]),(96,64,19,[0,8,12]),(128,96,24,[12,0,12]),(128,128,32,[12,0,7,12])]:
 z=w*h*3//2
 base=bytes(80+((x*29323 ^ y*17077 ^ x*y*421 ^ p*5123)>>4)%72 for p,(pw,ph) in enumerate(((w,h),(w//2,h//2),(w//2,h//2)))for y in range(ph)for x in range(pw))
 raw=b''.join(bytes(v+(amps[i//8] if i%2 else 0)for v in base)for i in range(n))
 buf=run([a.candidate,'vp9-adaptive-altref-encode80',w,h,n],raw);off=0;packets=[];hidden=[];show=[];keys=[]
 while off<len(buf):
  size,=struct.unpack_from('>I',buf,off);off+=4;d=buf[off:off+size];off+=size;assert len(d)==size and 0<size<=524288
  parts=split(d);assert len(parts)in (1,2)
  i=len(packets)
  if len(parts)==2:assert parts[0][0]&0x0e==0x04 and parts[1][0]&0x0e==0x06;hidden.append(i)
  elif d[0]&8:assert len(d)==1;show.append(i)
  elif d[0]&4==0:keys.append(i)
  packets.append(d)
 assert off==len(buf) and len(packets)==n and keys==list(range(0,n,16))
 groups=[min(8,n-i)for i in range(0,n,8)]
 expected_hidden=[i+int(i%16==0)for i in range(0,n,8)if min(8,n-i)>=3 and amps[i//8]>=8]
 expected_show=[i+min(8,n-i)-1 for i in range(0,n,8)if min(8,n-i)>=3 and amps[i//8]>=8]
 assert hidden==expected_hidden and show==expected_show,(hidden,show)
 ivf=struct.pack('<4sHH4sHHIIII',b'DKIF',0,32,b'VP90',w,h,25,1,n,0)+b''.join(struct.pack('<IQ',len(d),i)+d for i,d in enumerate(packets))
 meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_streams','-of','json','-f','ivf','-i','pipe:0'],ivf));s,=meta['streams'];assert (s['profile'],s['width'],s['height'],s['pix_fmt'])==('Profile 0',w,h,'yuv420p')
 assert [int(p['pts'])for p in meta['packets']]==list(range(n))
 assert [i for i,p in enumerate(meta['packets']) if 'K'in p['flags']]==keys
 ref=run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','ivf','-i','pipe:0','-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:1'],ivf)
 got=run([a.candidate,'vp9-temporal-decode',w,h,n],buf);assert got==ref and len(ref)==len(raw),('oracle mismatch',w,h,n,len(ref),len(got))
 for start in range(0,n,16):
  g=packets[start:start+16]
  localivf=struct.pack('<4sHH4sHHIIII',b'DKIF',0,32,b'VP90',w,h,25,1,len(g),0)+b''.join(struct.pack('<IQ',len(d),i)+d for i,d in enumerate(g))
  independent=run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','ivf','-i','pipe:0','-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:1'],localivf)
  localnative=run([a.candidate,'vp9-temporal-decode',w,h,len(g)],b''.join(struct.pack('>I',len(d))+d for d in g))
  assert independent==localnative==ref[start*z:(start+len(g))*z],('GOP not independently decoded',start)

 peak=0;rms=0
 for i in range(n):
  off=i*z
  for k in (w*h,w*h//4,w*h//4):
   e=[abs(x-y)for x,y in zip(raw[off:off+k],ref[off:off+k])];peak=max(peak,max(e));rms=max(rms,math.sqrt(sum(i*i for i in e)/k));off+=k
 assert peak<=32 and rms<=6,(w,h,n,peak,rms)
 # Contrast with genuinely forced unfiltered group8 encode. Active
 # filtered group's shown anchor must have changed reconstruction at least once.
 if n==8 and amps==[12]:
  assert expected_show==[7]
  unfiltered=run([a.candidate,'vp9-altref-group8-encode79',w,h,n],raw)
  unf=run([a.candidate,'vp9-temporal-decode',w,h,n],unfiltered)
  for j in expected_show:
   changed=sum(x!=y for x,y in zip(unf[j*z:(j+1)*z],ref[j*z:(j+1)*z]))
   filtered_change+=changed
   assert changed>100,('filter must alter first high motion group',changed)
 cases.append(dict(shape=[w,h],frames=n,group_amplitudes=amps,groups=groups,key_packets=keys,standalone_gops=(n+15)//16,hidden_packets=hidden,show_existing_packets=show,raw_bytes=len(ref),peak=peak,plane_rms=rms,native_exact=True,ivf_sha256=sha(ivf),oracle_sha256=sha(ref)))
for label,w,h,n,data in [('unaligned',34,32,8,bytes(34*32*12)),('over-shape',136,16,8,bytes(136*16*12)),('zero',16,16,0,b''),('partial-only',16,16,7,bytes(384*7)),('over-count',16,16,33,bytes(384*33)),('short',32,32,8,bytes(32*32*12-1)),('trailing',32,32,8,bytes(32*32*12+1))]:
 run([a.candidate,'vp9-adaptive-altref-encode80',w,h,n],data,False);rejected.append(label)
assert filtered_change>100,filtered_change
print(json.dumps(dict(profile='VP9 Profile0 lag8 motion-adaptive ALTREF with temporal filter strength1, closed GOP16 renewal, 25fps',filtered_change_samples=filtered_change,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected)))
