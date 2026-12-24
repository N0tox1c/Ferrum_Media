#!/usr/bin/env python3
"""AV1 Main/Professional high-depth monochrome still + low-delay sequence D/E cross-read."""
from pathlib import Path
import argparse,hashlib,json,math,struct,subprocess
from check_av1_sequence_high14 import units
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','fixture-generator'):
    p.add_argument('--'+n,required=True,type=Path);p.add_argument('--'+n+'-sha',required=True)
p.add_argument('--depth',type=int,choices=[10,12],required=True)
a=p.parse_args()
pix=f'gray{a.depth}le'
scale=1<<(a.depth-8)
profile=0 if a.depth==10 else 2
profile_name='Main' if a.depth==10 else 'Professional'
enc_cmd=f'av1-sequence-encode-gray{a.depth}'
dec_cmd=f'av1-sequence-decode-gray{a.depth}'
def samples(b):return struct.unpack('<'+'H'*(len(b)//2),b)

def sha(b):return hashlib.sha256(b).hexdigest()
pins={n:sha(getattr(a,n).read_bytes()) for n in ('candidate','ffmpeg','ffprobe','fixture_generator')}
for n,v in pins.items():
    if v!=getattr(a,n+'_sha'):raise ValueError('binary hash '+n)
if pins['ffmpeg']!='6b3bba63212e6ae3632a617609e80ecb31cea45e617e2f94cf6a50d496f1a662' or pins['ffprobe']!='4da69380320160561dc58818162fade986acf1ba6b73a6d91a12e7be37bf4678' or pins['fixture_generator']!='51ed6e2755d9e0a99607670e0783784be02bde417c933e7fc41ec5693b450983':raise ValueError('unqualified binaries')
def run(argv,data=b'',ok=True):
    r=subprocess.run(list(map(str,argv)),input=data,capture_output=True,timeout=240)
    if ok and r.returncode:raise ValueError(str(argv)+' '+r.stderr.decode(errors='replace')[:400])
    if not ok and (r.returncode<=0 or r.stdout):raise ValueError('unexpected success or unclean rejection')
    return r.stdout
for n in ('ffmpeg','ffprobe'):
    if not run([getattr(a,n),'-version']).startswith((n+' version 9.1 ').encode()):raise ValueError('wrong version')
def frame(w,h,t):
    return b"".join(struct.pack("<H",(16+(x*2+y*3+t*3+(x%17<3)*9)%210)*scale+((x+y+t)%scale)) for y in range(h) for x in range(w))
def ref_decode(obu,w,h,n):
    meta=json.loads(run([a.ffprobe,'-v','error','-f','obu','-count_packets','-show_streams','-show_frames','-show_entries','stream=codec_name,profile,width,height,pix_fmt,color_range,nb_read_packets:frame=key_frame,pict_type','-of','json','pipe:0'],obu))
    s,=meta['streams']
    if (s['codec_name'],s['profile'],s['width'],s['height'],s['pix_fmt'],s['color_range'],int(s['nb_read_packets']))!=('av1',profile_name,w,h,pix,'tv',n):raise ValueError(s)
    fs=meta['frames'];inter=sum(x['pict_type']=='P' for x in fs)
    if len(fs)!=n or not fs[0]['key_frame'] or (n>1 and not inter):raise ValueError('wrong frame count/types')
    ref=run([a.ffmpeg,'-nostdin','-v','error','-xerror','-f','obu','-c:v','libdav1d','-threads','1','-i','pipe:0','-pix_fmt',pix,'-color_range','tv','-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'],obu)
    if len(ref)!=w*h*n*2:raise ValueError('reference layout')
    return ref,inter
def native_decode(obu,w,h,n):
    if n==1:return run([a.candidate,'video-decode','av1',pix,w,h],obu)
    au=units(obu)
    if len(au)!=n:raise ValueError('AU count')
    dat=b''.join(struct.pack('>I',len(b))+b for b in au)
    return run([a.candidate,dec_cmd,w,h,n],dat)
cases=[];rejected=[]
for w,h,n in [(17,17,1),(34,18,1),(96,65,1),(320,240,1),(17,17,2),(34,18,9),(96,65,12),(160,96,4)]:
    raw=b''.join(frame(w,h,t) for t in range(n))
    common=[a.fixture_generator,'-nostdin','-v','error','-f','rawvideo','-pix_fmt',pix,'-s',f'{w}x{h}','-color_range','tv','-r',25,'-i','pipe:0','-frames:v',n,'-c:v','libaom-av1','-profile:v',profile,'-color_range','tv','-cpu-used',8,'-threads',1,'-lag-in-frames',0,'-g',8,'-crf',30]
    if n==1:common+=['-still-picture',1]
    fixture=run(common+['-f','obu','pipe:1'],raw)
    ref,inter=ref_decode(fixture,w,h,n)
    got=native_decode(fixture,w,h,n)
    if got!=ref:raise ValueError(f'libaom differential mismatch {w} {h} {n}, peak={max((abs(x-y) for x,y in zip(samples(got),samples(ref))),default=-1)}')
    cases.append({'origin':'libaom','operation':'decode','shape':[w,h],'frames':n,'inter_frames':inter,'bytes':len(ref),'decoded_sha256':sha(ref)})
    enc=run([a.candidate,'video-encode','av1',pix,w,h] if n==1 else [a.candidate,enc_cmd,w,h,n],raw)
    ref,inter=ref_decode(enc,w,h,n)
    actual=native_decode(enc,w,h,n)
    if actual!=ref:raise ValueError('native reconstruction mismatch')
    diff=[abs(x-y) for x,y in zip(samples(raw),samples(ref))];peak=max(diff);rms=math.sqrt(sum(x*x for x in diff)/len(diff))
    if peak>50*scale or rms>8*scale:raise ValueError(f'distortion {peak}/{rms}')
    cases.append({'origin':'rav1e','operation':'encode','shape':[w,h],'frames':n,'inter_frames':inter,'bytes':len(ref),'peak':peak,'rms':rms,'decoded_sha256':sha(ref)})
    if n==1 and w in (16,17):
        run([a.candidate,'video-decode','av1','yuv420p',w,h],fixture,False);rejected.append('monochrome negotiated chroma')
        run([a.candidate,'video-encode','av1',pix,w,h],raw[:-1],False);rejected.append('truncated still input')
        run([a.candidate,'video-decode','av1',pix,w+1,h],fixture,False);rejected.append('mismatched odd coded width')
        run([a.candidate,'video-encode','av1',pix,w,h],struct.pack('<H',1<<a.depth)+raw[2:],False);rejected.append('sample exceeds negotiated depth')
        run([a.candidate,'video-decode','av1','gray12le' if a.depth==10 else 'gray10le',w,h],fixture,False);rejected.append('mismatched bit depth')
    if n==2:
        run([a.candidate,enc_cmd,w,h,n],raw[:-1],False);rejected.append('truncated series input')
        au=units(fixture);data=b''.join(struct.pack('>I',len(b))+b for b in au)
        run([a.candidate,dec_cmd,w,h,n],data[:-1],False);rejected.append('truncated series packet')
print(json.dumps({'depth':a.depth,'status':'PASS_BOUNDED','binaries':pins,'passed':len(cases),'cases':cases,'rejected':rejected},indent=2))
