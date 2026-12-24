#!/usr/bin/env python3
"""AV1 Professional native decoded reconstruction (libaom and Ferrum/rav1e inputs)."""
from pathlib import Path
import argparse,hashlib,json,struct,subprocess
from check_av1_sequence_high14 import units
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','fixture-generator'):
    p.add_argument('--'+n,required=True,type=Path);p.add_argument('--'+n+'-sha',required=True)
p.add_argument('--profile',required=True,choices=('42210','42012','44412'))
a=p.parse_args()
fmt={'42210':'yuv422p10le','42012':'yuv420p12le','44412':'yuv444p12le'}[a.profile]
depth=10 if a.profile=='42210' else 12
scale=1<<(depth-8)
def sha(b):return hashlib.sha256(b).hexdigest()
pins={n:sha(getattr(a,n).read_bytes()) for n in ('candidate','ffmpeg','ffprobe','fixture_generator')}
for n,v in pins.items():
    if v!=getattr(a,n+'_sha'):raise ValueError('binary hash '+n)
if pins['ffmpeg']!='6b3bba63212e6ae3632a617609e80ecb31cea45e617e2f94cf6a50d496f1a662' or pins['ffprobe']!='4da69380320160561dc58818162fade986acf1ba6b73a6d91a12e7be37bf4678':raise ValueError('unqualified binaries')
if pins['fixture_generator']!='51ed6e2755d9e0a99607670e0783784be02bde417c933e7fc41ec5693b450983':raise ValueError('unqualified producer')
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
def native_decode(obu,w,h,n):
    if n==1:return run([a.candidate,'video-decode','av1',fmt,w,h],obu)
    au=units(obu)
    if len(au)!=n:raise ValueError('AU count')
    framed=b''.join(struct.pack('>I',len(b))+b for b in au)
    return run([a.candidate,'av1-sequence-decode-'+a.profile,w,h,n],framed)
def ref_decode(obu,w,h,n):
    meta=json.loads(run([a.ffprobe,'-v','error','-f','obu','-count_packets','-show_streams','-show_frames','-show_entries','stream=codec_name,profile,width,height,pix_fmt,color_range,nb_read_packets:frame=key_frame,pict_type','-of','json','pipe:0'],obu))
    s,=meta['streams']
    if (s['codec_name'],s['profile'],s['width'],s['height'],s['pix_fmt'],s['color_range'],int(s['nb_read_packets']))!=('av1','Professional',w,h,fmt,'tv',n):raise ValueError(s)
    fs=meta['frames'];inter=sum(x['pict_type']=='P' for x in fs)
    if len(fs)!=n or not fs[0]['key_frame'] or (n>1 and not inter):raise ValueError('wrong frame count/types')
    ref=run([a.ffmpeg,'-nostdin','-v','error','-xerror','-f','obu','-c:v','libdav1d','-threads','1','-i','pipe:0','-pix_fmt',fmt,'-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'],obu)
    return ref,inter
cases=[];rejected=[]
for w,h,n in [(16,16,1),(34,18,1),(96,64,1),(320,240,1),(16,16,2),(34,18,9),(96,64,12),(160,96,4)]:
    raw=b''.join(frame(w,h,t) for t in range(n))
    common=[a.fixture_generator,'-nostdin','-v','error','-f','rawvideo','-pix_fmt',fmt,'-s',f'{w}x{h}','-r',25,'-i','pipe:0','-frames:v',n,'-c:v','libaom-av1','-profile:v',2,'-cpu-used',8,'-threads',1,'-lag-in-frames',0,'-g',8,'-crf',30]
    if n==1:common+=['-still-picture',1]
    fixture=run(common+['-f','obu','pipe:1'],raw)
    enc=run([a.candidate,'video-encode','av1',fmt,w,h] if n==1 else [a.candidate,'av1-sequence-encode-'+a.profile,w,h,n],raw)
    for name,obu in [('libaom',fixture),('rav1e',enc)]:
        ref,inter=ref_decode(obu,w,h,n)
        actual=native_decode(obu,w,h,n)
        if len(ref)!=len(raw) or actual!=ref:
            vals=struct.unpack('<'+'H'*(len(ref)//2),ref);dec=struct.unpack('<'+'H'*(len(actual)//2),actual)
            raise ValueError(f'{name} differential mismatch {w} {h} {n}, peak={max((abs(x-y) for x,y in zip(vals,dec)),default=-1)}')
        cases.append({'origin':name,'profile':a.profile,'shape':[w,h],'frames':n,'inter_frames':inter,'bytes':len(ref),'decoded_sha256':sha(ref)})
    if n==1 and w==16:
        run([a.candidate,'video-decode','av1','yuv420p10le',w,h],fixture,False);rejected.append('Professional negotiated Main')
        other='yuv420p12le' if a.profile!='42012' else 'yuv444p12le'
        run([a.candidate,'video-decode','av1',other,w,h],fixture,False);rejected.append('Professional wrong chroma/depth')
    if n==2:
        au=units(fixture);data=b''.join(struct.pack('>I',len(b))+b for b in au)
        run([a.candidate,'av1-sequence-decode-'+a.profile,w,h,n],data[:-1],False);rejected.append('truncated series packet')
        run([a.candidate,'av1-sequence-decode-'+a.profile,w,h,1],struct.pack('>I',len(au[1]))+au[1],False);rejected.append('leading inter')
print(json.dumps({'status':'PASS_BOUNDED','binaries':pins,'profile':a.profile,'passed':len(cases),'cases':cases,'rejected':rejected},indent=2))
