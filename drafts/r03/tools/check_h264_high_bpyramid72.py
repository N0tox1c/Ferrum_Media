#!/usr/bin/env python3
"""Native AVC High CABAC two or three closed 7-frame GOPs with reference B pyramid; FFmpeg9.1 independent decode."""
import argparse,hashlib,json,math,struct,subprocess,re,random
from pathlib import Path
from check_h264_sequence11 import sample, nal_units, Bits
p=argparse.ArgumentParser(description=__doc__)
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert sha(Path(v).read_bytes())==h
def run(c,b=b'',ok=True,stderr=False):
 r=subprocess.run(list(map(str,c)),input=b,capture_output=True,timeout=240)
 if ok:assert r.returncode==0,(c,r.stderr.decode(errors='replace'))
 else:assert r.returncode>0 and not r.stdout,(c,r.returncode)
 return r.stderr if stderr else r.stdout
for b,n in ((a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')):assert run([b,'-version']).startswith((n+' version 9.1 ').encode())
def rank(i):
 g,j=divmod(i,7);return g*7+(0 if j==0 else (j-1)//3*3+[3,1,2][(j-1)%3])
cases=[];rejected=[]
for w,h,n,static in [(32,32,14,True),(16,16,14,False),(64,48,21,False),(128,96,21,False),(128,128,14,False),(96,64,14,False)]:
 extent=w*h*3//2
 wave=w==96
 if wave:
  # Smooth moving curved textures plus tiny deterministic sensor-like noise.
  # The encoder's screen-content veto stays active on other fixtures.
  rng=random.Random(71);pixels=bytearray()
  for t in range(n):
   for pw,ph in [(w,h),(w//2,h//2),(w//2,h//2)]:
    for y in range(ph):
     for x in range(pw):
      v=128+55*math.sin((x+t*2+y*0.4)/6)+30*math.cos((y+t+x*0.3)/9)+rng.randrange(-2,3)
      pixels.append(round(max(16,min(235,v))))
  raw=bytes(pixels)
 else:raw=b''.join(bytes([128])*extent if static else sample(w,h,i)for i in range(n))
 packed=run([a.candidate,'h264-high-bpyramid-encode72',w,h,n],raw);p=0;packets=[];offset={};pos=0
 for i in range(n):
  t,d,key,k=struct.unpack_from('>qqBI',packed,p);assert (t,d,key)==(rank(i)-7,i-8,int(i%7==0)) and t>=d and 0<k<=524288
  au=packed[p+21:p+21+k];assert len(au)==k;packets.append(au);offset[pos]=rank(i);pos+=k;p+=21+k
 # High bitstream cannot be admitted under the Main reconstruction fixture.
 run([a.candidate,"h264-main-bpyramid-reconstruct71",w,h,n],packed,False);rejected.append('main-provider-high-au-'+str(w)+'x'+str(h))
 # Each GOP carries real reference B slices, not simply reordered leaf B.
 ref_b_count=0;leaf_count=0
 for i,au in enumerate(packets):
  vcl=[nal for nal in re.split(rb'\x00{2,3}\x01',au)[1:] if nal[0]&31 in (1,5)]
  assert len(vcl)==1
  nal=vcl[0];j=i%7
  if j in (2,5):assert nal[0]&96;ref_b_count+=1
  if j in (3,6):assert not nal[0]&96;leaf_count+=1
 assert ref_b_count==leaf_count==2*(n//7)
 assert p==len(packed);annex=b''.join(packets)
 meta=json.loads(run([a.ffprobe,'-v','error','-show_frames','-show_streams','-of','json','-f','h264','-i','pipe:0'],annex));s,=meta['streams'];frames=meta['frames'];assert len(frames)==n and (s['profile'],s['width'],s['height'],s['pix_fmt'])==('High',w,h,'yuv420p')
 assert [(offset[int(f['pkt_pos'])],f['pict_type'],f['key_frame']) for f in frames]==[(i,'I' if i%7==0 else 'P' if i%7%3==0 else 'B',int(i%7==0)) for i in range(n)]
 assert int(s['has_b_frames'])>=1
 ref=run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','h264','-i','pipe:0','-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:1'],annex);assert len(ref)==len(raw)
 got=run([a.candidate,"h264-high-bpyramid-reconstruct72",w,h,n],packed);assert got==ref,("native backend reconstruction mismatch",w,h,n)
 # Different reconstructed samples on moving, textured input establish
 # that High is a real coding path rather than just a rewritten SPS/PPS.
 changed_vs_main=0
 if wave:
  m=run([a.candidate,'h264-main-bpyramid-encode71',w,h,n],raw);mp=0;ma=[]
  for i in range(n):
   mt,md,mk,mn=struct.unpack_from('>qqBI',m,mp)
   assert (mt,md,mk)==(rank(i)-7,i-8,int(i%7==0));ma.append(m[mp+21:mp+21+mn]);mp+=21+mn
  assert mp==len(m)
  mr=run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','h264','-i','pipe:0','-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:1'],b''.join(ma))
  assert len(mr)==len(ref)
  changed_vs_main=sum(x!=y for x,y in zip(mr,ref));assert changed_vs_main>0

 # Each GOP must decode from its own IDR, with no preceding GOP state.
 for start in range(0,n,7):
  local=run([a.ffmpeg,'-v','error','-xerror','-threads','1','-f','h264','-i','pipe:0','-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:1'],b''.join(packets[start:start+7]))
  assert local==ref[start*extent:(start+7)*extent],("GOP is not standalone",start)
 # A record for the later IDR must keep both global time and key status.
 cursor=sum(21+len(x) for x in packets[:7]);bad_record=bytearray(packed);bad_record[cursor+16]=0
 run([a.candidate,"h264-high-bpyramid-reconstruct72",w,h,n],bytes(bad_record),False);rejected.append('later-IDR-key-'+str(w)+'x'+str(h))
 for field,off in [('pts',0),('dts',8)]:
  bad_record=bytearray(packed);new_time=struct.unpack_from('>q',packed,cursor+off)[0]+1;struct.pack_into('>q',bad_record,cursor+off,new_time)
  run([a.candidate,"h264-high-bpyramid-reconstruct72",w,h,n],bytes(bad_record),False);rejected.append('later-IDR-'+field+'-'+str(w)+'x'+str(h))
 peak=0;rms=0
 for i in range(n):
  off=i*extent
  for k in (w*h,w*h//4,w*h//4):
   e=[abs(x-y)for x,y in zip(raw[off:off+k],ref[off:off+k])];peak=max(peak,max(e));rms=max(rms,math.sqrt(sum(i*i for i in e)/k));off+=k
 assert peak<=32 and rms<=6,(w,h,n,peak,rms)
 if static:assert ref==raw and max(len(p)for i,p in enumerate(packets) if i%7)<len(packets[0])
 trace=run([a.ffmpeg,'-v','info','-f','h264','-i','pipe:0','-c','copy','-bsf:v','trace_headers','-f','null','-'],annex,stderr=True).decode(errors='replace')
 cabac=len(re.findall(r'entropy_coding_mode_flag.*?= 1',trace));transform=len(re.findall(r'transform_8x8_mode_flag.*?= 1',trace));assert cabac>0 and transform>0
 ref_caps=re.findall(r'max_num_ref_frames.*?= (\d+)',trace);assert ref_caps and set(ref_caps)=={'3'}
 p_three=0
 for sl in re.split(r'Slice Header',trace)[1:]:
  if re.search(r'slice_type\s+\S+\s+= (?:0|5)\b',sl) and re.search(r'num_ref_idx_l0_active_minus1.*?= 2\b',sl):p_three+=1
 assert p_three==n//7,('three-reference P anchors not observed',p_three,n)
 b_slices=len(re.findall(r'slice_type\s+\S+\s+= (?:1|6)\b',trace));assert b_slices==4*(n//7),(b_slices,n)
 mb=run([a.ffmpeg,'-v','debug','-debug','mb_type','-threads','1','-f','h264','-i','pipe:0','-f','null','-'],annex,stderr=True).decode(errors='replace')
 b_rows=[];in_b=False
 for line in mb.splitlines():
  if 'New frame, type:' in line:in_b=line.rstrip().endswith(': B')
  elif in_b:
   row=re.match(r'\[h264[^]]+\]\s+\d+\s+([A-Za-z<>|+ -]+)$',line)
   if row:b_rows.append(row.group(1))
 direct=sum(x.count('d')+x.count('D')for x in b_rows)
 bi=sum(x.count('X')for x in b_rows)
 assert (not static or direct>0) and (w<64 or direct>0 and bi>0),('no observed direct/bidirectional B macroblocks',w,h,direct,bi)
 cases.append(dict(gops=n//7,standalone_gop_decode_exact=True,native_reconstruction_exact=True,shape=[w,h],frames=n,b_frames=4*(n//7),reference_b_frames=ref_b_count,three_reference_p_slices=p_three,changed_vs_main_samples=changed_vs_main,leaf_b_frames=leaf_count,p_frames=2*(n//7),reorder_depth=int(s['has_b_frames']),debug_direct_mb_observations=direct,debug_bidir_mb_observations=bi,cabac_flags=cabac,transform8x8_enabled_flags=transform,raw_bytes=len(ref),peak=peak,plane_rms=rms,au_sizes=[len(x)for x in packets],annexb_sha256=sha(annex),oracle_sha256=sha(ref)))
for label,w,h,n,data in [('unaligned',34,32,14,bytes(34*32*21)),('over-shape',144,16,14,bytes(144*16*21)),('zero',16,16,0,b''),('over-count',16,16,28,bytes(384*28)),('incomplete',16,16,5,bytes(384*5)),('single-gop',16,16,7,bytes(384*7)),('partial-final-gop',16,16,15,bytes(384*15)),('no-b',16,16,1,bytes(384)),('short',32,32,14,bytes(32*32*21-1)),('trailing',32,32,14,bytes(32*32*21+1))]:
 run([a.candidate,'h264-high-bpyramid-encode72',w,h,n],data,False);rejected.append(label)
print(json.dumps(dict(profile='AVC High I420 CABAC multiple closed 7-frame GOP reference B pyramid, 25fps packet clock',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected)))
