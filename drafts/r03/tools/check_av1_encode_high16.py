#!/usr/bin/env python3
"""Ten-bit Main still/low-delay sequence encoding against pinned FFmpeg/libdav1d."""
import argparse,hashlib,json,math,struct,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe'):
    p.add_argument('--'+n,required=True,type=Path);p.add_argument('--'+n+'-sha',required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
pins={n:sha(getattr(a,n).read_bytes()) for n in ('candidate','ffmpeg','ffprobe')}
for n,v in pins.items():
    if v!=getattr(a,n+'_sha'):raise ValueError(n+' binary hash mismatch')
if pins['ffmpeg']!='6b3bba63212e6ae3632a617609e80ecb31cea45e617e2f94cf6a50d496f1a662' or pins['ffprobe']!='4da69380320160561dc58818162fade986acf1ba6b73a6d91a12e7be37bf4678':raise ValueError('wrong pinned reference')
def run(argv,data=None,ok=True):
    r=subprocess.run(list(map(str,argv)),input=data,capture_output=True,timeout=240)
    if ok and r.returncode:raise ValueError(r.stderr.decode(errors='replace')[:500])
    if not ok and (not r.returncode or r.stdout):raise ValueError('accepted invalid input')
    return r.stdout
for n in ('ffmpeg','ffprobe'):
    if not run([getattr(a,n),'-version']).startswith((n+' version 9.1 ').encode()):raise ValueError('wrong version')
def frame(w,h,t):
    # All low bits vary; distinct chroma planes and coherent temporal motion.
    values=[64+(x*dx+y*dy+t*7+((x+t)%17<3)*64)%span
        for pw,ph,span,dx,dy in [(w,h,820,11,13),(w//2,h//2,840,19,3),(w//2,h//2,840,3,17)]
        for y in range(ph) for x in range(pw)]
    return struct.pack('<'+'H'*len(values),*values)
cases=[]
with tempfile.TemporaryDirectory() as td:
    path=Path(td)/'coded.obu'
    for mode,w,h,count in [('still',16,16,1),('still',34,18,1),('still',160,96,1),('still',640,480,1),
                            ('sequence',16,16,10),('sequence',34,18,9),('sequence',96,64,12),('sequence',320,240,4)]:
        raw=b''.join(frame(w,h,t) for t in range(count))
        args=([a.candidate,'video-encode','av1','yuv420p10le',w,h] if mode=='still' else [a.candidate,'av1-sequence-encode-high',w,h,count])
        enc=run(args,raw);path.write_bytes(enc)
        meta=json.loads(run([a.ffprobe,'-v','error','-f','obu','-count_packets','-show_streams','-show_frames','-show_entries','stream=codec_name,profile,width,height,pix_fmt,color_range,nb_read_packets:frame=key_frame,pict_type,width,height','-of','json',path]))
        s,=meta['streams']
        if (s['codec_name'],s['profile'],s['width'],s['height'],s['pix_fmt'],s['color_range'],int(s['nb_read_packets']))!=('av1','Main',w,h,'yuv420p10le','tv',count):raise ValueError('wrong stream params')
        frames=meta['frames']; keys=sum(x['key_frame'] for x in frames); inter=sum(x['pict_type']=='P' for x in frames)
        if len(frames)!=count or not frames[0]['key_frame'] or (mode=='sequence' and not inter):raise ValueError('wrong picture count/key/inter')
        dec=run([a.ffmpeg,'-nostdin','-v','error','-xerror','-f','obu','-c:v','libdav1d','-threads','1','-i',path,'-map','0:v:0','-c:v','rawvideo','-threads','1','-pix_fmt','yuv420p10le','-f','rawvideo','pipe:1'])
        if len(dec)!=len(raw):raise ValueError('wrong decoded extent')
        src=struct.unpack('<'+'H'*(len(raw)//2),raw);dst=struct.unpack('<'+'H'*(len(dec)//2),dec)
        diff=[x-y for x,y in zip(src,dst)]; peak=max(map(abs,diff)); rms=math.sqrt(sum(v*v for v in diff)/len(diff))
        if max(dst)>1023 or peak>200 or rms>32:raise ValueError(f'wrong component range or fixture distortion {peak}/{rms}')
        cases.append({'mode':mode,'shape':[w,h],'frames':count,'key_frames':keys,'inter_frames':inter,'sample_values':len(src),'peak':peak,'rms':rms,'coded_bytes':len(enc),'decoded_sha256':sha(dec)})
    rejected=[]
    for mode in ('still','sequence'):
        args=[a.candidate,'video-encode','av1','yuv420p10le',16,16] if mode=='still' else [a.candidate,'av1-sequence-encode-high',16,16,1]
        bad=bytearray(frame(16,16,0));bad[1]=4
        run(args,bytes(bad),False);rejected.append(mode+' out of range lane')
        run(args,bytes(bad[:-1]),False);rejected.append(mode+' truncated extent')
print(json.dumps({'status':'PASS_BOUNDED','binaries':pins,'passed':len(cases),'cases':cases,'rejected':rejected},indent=2))
