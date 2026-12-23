#!/usr/bin/env python3
"""Independent MPEG-1 intra decoder check. Thresholds for quantizer 2/flat matrix: PSNR>=38 dB and peak<=12 per plane."""
import argparse,hashlib,json,math,random,subprocess
from pathlib import Path
def run(args,data=None):
    p=subprocess.run(list(map(str,args)),input=data,capture_output=True,timeout=60)
    if p.returncode:raise ValueError(p.stderr[:500].decode(errors='replace'))
    return p.stdout
def need(test,msg):
    if not test:raise ValueError(msg)
def sha(b):return hashlib.sha256(b).hexdigest()
def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
    p.add_argument('--codec',choices=['mpeg1video','mpeg2video'],default='mpeg1video')
    a=p.parse_args();bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
    digests={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,v in digests.items():need(v==getattr(a,n+'_sha'),'digest mismatch: '+n)
    for n in ('ffmpeg','ffprobe'):need(run([bins[n],'-version']).decode().splitlines()[0].startswith(n+' version 9.1 '),'wrong oracle')
    cases=[]
    for w,h,kind in [(16,16,'flat'),(32,48,'blocks'),(64,48,'check'),(80,64,'ramp'),(256,256,'noise')]:
        rng=random.Random(23488);planes=[]
        for c in range(3):
            pw=w if not c else w//2;ph=h if not c else h//2
            planes.append(bytes((([29,64,220][c]) if kind=='flat' else
                                (255*((x//8+y//8+c)%2)) if kind=='blocks' else
                                (16+224*((x+y+c)%2)) if kind=='check' else
                                ((x*4+y*7+c*93)%256) if kind=='ramp' else
                                rng.randrange(256)) for y in range(ph) for x in range(pw)))
        raw=b''.join(planes)
        coded=run([bins['candidate'],'video-encode',a.codec,'yuv420p',w,h],raw)
        j=json.loads(run([bins['ffprobe'],'-v','error','-f','mpegvideo','-show_streams','-show_frames','-of','json','pipe:0'],coded))
        s,=j['streams'];f,=j['frames']
        need((s['width'],s['height'],s['pix_fmt'],s['codec_name'],s['avg_frame_rate'])==(w,h,'yuv420p',a.codec,'25/1'),'stream contract')
        need((f['key_frame'],f['pict_type'])==(1,'I'),'not one keyframe')
        out=run([bins['ffmpeg'],'-v','error','-xerror','-err_detect','explode','-f','mpegvideo','-i','pipe:0','-pix_fmt','yuv420p','-threads','1','-c:v','rawvideo','-f','rawvideo','pipe:1'],coded)
        need(len(out)==len(raw),'decoded extent')
        off=0;metrics=[]
        for plane in planes:
            err=[abs(x-y) for x,y in zip(plane,out[off:off+len(plane)])];off+=len(plane)
            mse=sum(e*e for e in err)/len(err);peak=max(err)
            psnr=10*math.log10(255**2/mse) if mse else None
            need(peak<=12 and (psnr is None or psnr>=38),f'{kind} peak={peak} psnr={psnr}')
            if kind in ('flat','blocks'):need(peak==0,'flat block not exact')
            metrics.append({'peak':peak,'psnr_db':psnr})
        cases.append({'case':f'{w}x{h}:{kind}','coded_sha256':sha(coded),'planes':metrics,'result':'PASS'})
    print(json.dumps({'profile':a.codec+'-intra-yuv420p8-25fps','result':'PASS','binaries':digests,'passed':len(cases),'cases':cases},indent=2))
if __name__=='__main__':main()
