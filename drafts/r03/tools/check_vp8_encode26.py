#!/usr/bin/env python3
"""Independent VP8 intra encode verification, exact decoded reconstruction vs FFmpeg 9.1."""
import argparse,hashlib,json,math,random,struct,subprocess
from pathlib import Path
def sha(x):return hashlib.sha256(x).hexdigest()
def need(x,m):
    if not x:raise ValueError(m)
def run(argv,data=None,ok=True):
    p=subprocess.run(list(map(str,argv)),input=data,capture_output=True,timeout=240)
    if ok:need(p.returncode==0,f'exit {p.returncode}: {p.stderr[:500]!r}')
    else:need(p.returncode>0 and not p.stdout,'unexpected success or dirty rejection')
    return p.stdout
p=argparse.ArgumentParser(description=__doc__)
for n in ('candidate','ffmpeg','ffprobe'):
    p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
a=p.parse_args()
bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
pins={n:sha(b.read_bytes()) for n,b in bins.items()}
for n,v in pins.items():need(v==getattr(a,n+'_sha'),'binary pin mismatch')
need(pins['ffmpeg']=='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651','unqualified FFmpeg')
need(pins['ffprobe']=='4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154','unqualified FFprobe')
for n in ('ffmpeg','ffprobe'):need(run([bins[n],'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference')
fm,ff,fp=(bins[n] for n in ('candidate','ffmpeg','ffprobe'))
cases=[];rejected=[]
for w,h,k in [(16,16,'gradient'),(17,19,'edges'),(34,18,'gradient'),(63,47,'gradient'),(95,65,'noise'),(96,64,'gradient'),(160,96,'checkerboard'),(320,240,'noise')]:
    rand=random.Random(741)
    planes=[(w,h,210,2,3),((w+1)//2,(h+1)//2,220,4,1),((w+1)//2,(h+1)//2,190,1,5)]
    def val(x,y,i,span,dx,dy):
        if k=='noise':return 16+rand.randrange(220)
        if k=='checkerboard':return 16+((x//7+y//5+i)&1)*200
        if k=='edges':return 16+(x*13+y*7+i*77)%220
        return 16+(x*dx+y*dy+(x%17<3)*9)%span
    raw=bytes(val(x,y,i,span,dx,dy) for i,(pw,ph,span,dx,dy) in enumerate(planes) for y in range(ph) for x in range(pw))
    pkt=run([fm,'video-encode','vp8','yuv420p',w,h],raw)
    need(pkt[0]&31==16 and pkt[3:6]==b'\x9d\x01\x2a','not a shown version-zero keyframe')
    need(struct.unpack_from('<HH',pkt,6)==(w,h),'coded dimensions')
    ivf=struct.pack('<4sHH4sHHIIII',b'DKIF',0,32,b'VP80',w,h,25,1,1,0)+struct.pack('<IQ',len(pkt),0)+pkt
    meta=json.loads(run([fp,'-v','error','-f','ivf','-i','pipe:0','-show_packets','-show_streams','-show_entries','stream=codec_name,width,height,pix_fmt:packet=flags,size','-of','json'],ivf))
    s,=meta['streams'];q,=meta['packets']
    need((s['codec_name'],s['width'],s['height'],s['pix_fmt'])==('vp8',w,h,'yuv420p') and 'K' in q['flags'] and int(q['size'])==len(pkt),'reference stream/packet metadata')
    ref=run([ff,'-v','error','-nostdin','-f','ivf','-i','pipe:0','-frames:v',1,'-pix_fmt','yuv420p','-c:v','rawvideo','-threads',1,'-f','rawvideo','pipe:1'],ivf)
    native=run([fm,'video-decode','vp8','yuv420p',w,h],pkt)
    need(len(raw)==len(ref) and native==ref,'native decoder differs from independent FFmpeg reconstruction')
    err=[abs(x-y) for x,y in zip(raw,ref)];peak=max(err);rms=math.sqrt(sum(e*e for e in err)/len(err))
    need(peak<=12 and rms<=3,f'quality limit {w}x{h}/{k}: peak {peak}, rms {rms}')
    cases.append({'shape':[w,h],'source':k,'raw_bytes':len(raw),'packet_bytes':len(pkt),'peak':peak,'rms':rms,'reconstruction_sha256':sha(ref),'packet_sha256':sha(pkt)})
for label,fmt,w,h,raw in [('truncated-chroma','yuv420p',17,19,bytes(17*19+2*9*10-1)),
                          ('oversize','yuv420p',321,16,bytes(321*16+2*161*8)),
                          ('undersize','yuv420p',15,16,bytes(15*16+2*8*8)),
                          ('unsupported-format','rgb24',16,16,bytes(16*16*3))]:
    run([fm,'video-encode','vp8',fmt,w,h],raw,False);rejected.append(label)
for n,v in pins.items():need(sha(bins[n].read_bytes())==v,'binary changed during check')
print(json.dumps({'scope':'VP8 version-zero shown independent keyframes only, I420 fixed qindex8 (no inter encoder, no rate control)',
    'status':'PASS_BOUNDED','passed':len(cases),'binaries':pins,'cases':cases,'rejected':rejected},indent=2))
