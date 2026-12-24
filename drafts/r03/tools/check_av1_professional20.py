#!/usr/bin/env python3
"""AV1 Professional high-depth encode (FFmpeg/libdav1d external decoder)."""
from pathlib import Path
import argparse,hashlib,json,math,struct,subprocess
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe'):
    p.add_argument('--'+n,required=True,type=Path);p.add_argument('--'+n+'-sha',required=True)
p.add_argument('--profile',required=True,choices=('42210','42012','44412'))
a=p.parse_args()
fmt={'42210':'yuv422p10le','42012':'yuv420p12le','44412':'yuv444p12le'}[a.profile]
depth=10 if a.profile=='42210' else 12
scale=1<<(depth-8)
def sha(b):return hashlib.sha256(b).hexdigest()
pins={n:sha(getattr(a,n).read_bytes()) for n in ('candidate','ffmpeg','ffprobe')}
for n,v in pins.items():
    if v!=getattr(a,n+'_sha'):raise ValueError('binary hash '+n)
if pins['ffmpeg']!='6b3bba63212e6ae3632a617609e80ecb31cea45e617e2f94cf6a50d496f1a662' or pins['ffprobe']!='4da69380320160561dc58818162fade986acf1ba6b73a6d91a12e7be37bf4678':raise ValueError('unqualified binaries')
def run(argv,data=b'',ok=True):
    r=subprocess.run(list(map(str,argv)),input=data,capture_output=True,timeout=240)
    if ok and r.returncode:raise ValueError(str(argv)+' '+r.stderr.decode(errors='replace')[:400])
    if not ok and (r.returncode<=0 or r.stdout):raise ValueError('unexpected success or unclean rejection')
    return r.stdout
for n in ('ffmpeg','ffprobe'):
    if not run([getattr(a,n),'-version']).startswith((n+' version 9.1 ').encode()):raise ValueError('wrong version')
def frame(w,h,t):
    cw=w if a.profile=='44412' else w//2
    ch=h//2 if a.profile=='42012' else h
    vals=[16*scale+((x*dx+y*dy+t*3+(x%17<3)*9)*scale+(x+y+t)%scale)%(span*scale)
          for pw,ph,span,dx,dy in [(w,h,210,2,3),(cw,ch,220,4,1),(cw,ch,190,1,5)] for y in range(ph) for x in range(pw)]
    return struct.pack('<'+'H'*len(vals),*vals)
cases=[];rejected=[]
for w,h,n in [(16,16,1),(34,18,1),(96,64,1),(320,240,1),(16,16,2),(34,18,9),(96,64,12),(160,96,4)]:
    raw=b''.join(frame(w,h,t) for t in range(n))
    cmd=[a.candidate,'video-encode','av1',fmt,w,h] if n==1 else [a.candidate,'av1-sequence-encode-'+a.profile,w,h,n]
    obu=run(cmd,raw)
    meta=json.loads(run([a.ffprobe,'-v','error','-f','obu','-count_packets','-show_streams','-show_frames','-show_entries','stream=codec_name,profile,width,height,pix_fmt,color_range,nb_read_packets:frame=key_frame,pict_type','-of','json','pipe:0'],obu))
    s,=meta['streams']
    if (s['codec_name'],s['profile'],s['width'],s['height'],s['pix_fmt'],s['color_range'],int(s['nb_read_packets']))!=('av1','Professional',w,h,fmt,'tv',n):raise ValueError(s)
    fs=meta['frames'];inter=sum(x['pict_type']=='P' for x in fs)
    if len(fs)!=n or not fs[0]['key_frame'] or (n>1 and not inter):raise ValueError('wrong frame count/types')
    ref=run([a.ffmpeg,'-nostdin','-v','error','-xerror','-f','obu','-c:v','libdav1d','-threads','1','-i','pipe:0','-pix_fmt',fmt,'-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'],obu)
    if len(ref)!=len(raw):raise ValueError('reference layout')
    vals=struct.unpack('<'+'H'*(len(raw)//2),raw);dec=struct.unpack('<'+'H'*(len(ref)//2),ref)
    diff=[abs(x-y) for x,y in zip(vals,dec)];peak=max(diff);rms=math.sqrt(sum(x*x for x in diff)/len(diff))
    if max(dec)>=1<<depth or peak>50*scale or rms>8*scale:raise ValueError(f'distortion {peak}/{rms}')
    cases.append({'profile':a.profile,'shape':[w,h],'frames':n,'inter_frames':inter,'sample_values':len(vals),'peak':peak,'rms':rms,'reference_sha256':sha(ref)})
    if n==1 and w==16 or n==2:
        run(cmd,raw[:-1],False);rejected.append('truncated still' if n==1 else 'truncated sequence')
        bad=bytearray(raw);bad[1]=1<<(depth-8)
        run(cmd,bytes(bad),False);rejected.append('still lane out of range' if n==1 else 'sequence lane out of range')
print(json.dumps({'status':'PASS_BOUNDED','binaries':pins,'profile':a.profile,'passed':len(cases),'cases':cases,'rejected':rejected},indent=2))
