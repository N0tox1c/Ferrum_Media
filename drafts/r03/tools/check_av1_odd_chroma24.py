#!/usr/bin/env python3
"""AV1 odd-size chroma still D/E and sequence decode (Main/High/Professional); inter encode rejected."""
from pathlib import Path
import argparse,hashlib,json,math,struct,subprocess
from check_av1_sequence_high14 import units
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','fixture-generator'):
    p.add_argument('--'+n,required=True,type=Path);p.add_argument('--'+n+'-sha',required=True)
p.add_argument('--profile',required=True,choices=('420','42010','444','42210','42012','44412'))
a=p.parse_args()
fmt,depth,profile,suffix = {
    '420':('yuv420p',8,0,''), '42010':('yuv420p10le',10,0,'-high'),
    '444':('yuv444p',8,1,'-444'), '42210':('yuv422p10le',10,2,'-42210'),
    '42012':('yuv420p12le',12,2,'-42012'), '44412':('yuv444p12le',12,2,'-44412'),
}[a.profile]
profile_name=('Main','High','Professional')[profile]
enc_cmd='av1-sequence-encode'+suffix
dec_cmd='av1-sequence-decode'+suffix
def samples(b):return b if depth==8 else struct.unpack('<'+'H'*(len(b)//2),b)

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
    cw=w if a.profile in ('444','44412') else (w+1)//2
    ch=(h+1)//2 if a.profile in ('420','42010','42012') else h
    vals=[16*scale+((x*dx+y*dy+t*3+(x%17<3)*9)*scale+(x+y+t)%scale)%(span*scale)
          for pw,ph,span,dx,dy in [(w,h,210,2,3),(cw,ch,220,4,1),(cw,ch,190,1,5)] for y in range(ph) for x in range(pw)]
    return bytes(vals) if depth==8 else struct.pack('<'+'H'*len(vals),*vals)
def native_decode(obu,w,h,n):
    if n==1:return run([a.candidate,'video-decode','av1',fmt,w,h],obu)
    au=units(obu)
    if len(au)!=n:raise ValueError('AU count')
    framed=b''.join(struct.pack('>I',len(b))+b for b in au)
    return run([a.candidate,dec_cmd,w,h,n],framed)
def ref_decode(obu,w,h,n):
    meta=json.loads(run([a.ffprobe,'-v','error','-f','obu','-count_packets','-show_streams','-show_frames','-show_entries','stream=codec_name,profile,width,height,pix_fmt,color_range,nb_read_packets:frame=key_frame,pict_type','-of','json','pipe:0'],obu))
    s,=meta['streams']
    if (s['codec_name'],s['profile'],s['width'],s['height'],s['pix_fmt'],s['color_range'],int(s['nb_read_packets']))!=('av1',profile_name,w,h,fmt,'tv',n):raise ValueError(s)
    fs=meta['frames'];inter=sum(x['pict_type']=='P' for x in fs)
    if len(fs)!=n or not fs[0]['key_frame'] or (n>1 and not inter):raise ValueError('wrong frame count/types')
    ref=run([a.ffmpeg,'-nostdin','-v','error','-xerror','-f','obu','-c:v','libdav1d','-threads','1','-i','pipe:0','-pix_fmt',fmt,'-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'],obu)
    return ref,inter
cases=[];rejected=[]
for w,h,n in [(17,17,1),(33,18,1),(96,65,1),(319,239,1),(17,17,2),(33,18,9),(96,65,12),(159,95,4)]:
    raw=b''.join(frame(w,h,t) for t in range(n))
    common=[a.fixture_generator,'-nostdin','-v','error','-f','rawvideo','-pix_fmt',fmt,'-s',f'{w}x{h}','-r',25,'-i','pipe:0','-frames:v',n,'-c:v','libaom-av1','-profile:v',profile,'-cpu-used',8,'-threads',1,'-lag-in-frames',0,'-g',8,'-crf',30]
    if n==1:common+=['-still-picture',1]
    fixture=run(common+['-f','obu','pipe:1'],raw)
    streams=[('libaom',fixture)]
    if n==1:streams.append(('rav1e',run([a.candidate,'video-encode','av1',fmt,w,h],raw)))
    else:
        run([a.candidate,enc_cmd,w,h,n],raw,False);rejected.append(f'odd chroma sequence encode {w}x{h}/{n}')
    for name,obu in streams:
        ref,inter=ref_decode(obu,w,h,n)
        actual=native_decode(obu,w,h,n)
        if len(ref)!=len(raw) or actual!=ref:
            vals=samples(ref);dec=samples(actual)
            raise ValueError(f'{name} differential mismatch {w} {h} {n}, peak={max((abs(x-y) for x,y in zip(vals,dec)),default=-1)}')
        row={'origin':name,'profile':a.profile,'shape':[w,h],'frames':n,'inter_frames':inter,'bytes':len(ref),'decoded_sha256':sha(ref)}
        if name=='rav1e':
            diff=[abs(x-y) for x,y in zip(samples(raw),samples(ref))]
            row.update(peak=max(diff),rms=math.sqrt(sum(x*x for x in diff)/len(diff)))
            if row['peak']>50*scale or row['rms']>8*scale:raise ValueError(f'distortion {row}')
        cases.append(row)
    if n==1 and w==17:
        run([a.candidate,'video-decode','av1','gray',w,h],fixture,False);rejected.append('wrong negotiated chroma')
        run([a.candidate,'video-decode','av1',fmt,w+1,h],fixture,False);rejected.append('wrong width')
        run([a.candidate,'video-encode','av1',fmt,w,h],raw[:-1],False);rejected.append('truncated chroma INPUT')
    if n==2:
        au=units(fixture);data=b''.join(struct.pack('>I',len(b))+b for b in au)
        run([a.candidate,dec_cmd,w,h,n],data[:-1],False);rejected.append('truncated series packet')
        run([a.candidate,dec_cmd,w,h,1],struct.pack('>I',len(au[1]))+au[1],False);rejected.append('leading inter')
print(json.dumps({'status':'PASS_BOUNDED','binaries':pins,'profile':a.profile,'passed':len(cases),'cases':cases,'rejected':rejected},indent=2))
