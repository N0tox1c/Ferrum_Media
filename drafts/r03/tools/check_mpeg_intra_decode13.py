#!/usr/bin/env python3
"""Compare bounded MPEG I decode against FFmpeg 9.1 on exact bytes; max <= 2 per pixel. No host filtering."""
import argparse, hashlib, json, math, random, subprocess
from pathlib import Path
def run(args,data):
    r=subprocess.run(list(map(str,args)),input=data,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=60)
    if r.returncode:raise ValueError(r.stderr[:1000])
    return r.stdout
def sha(x):return hashlib.sha256(x).hexdigest()
def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('ffmpeg','candidate'):
        p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
    a=p.parse_args();f=a.ffmpeg.resolve();c=a.candidate.resolve()
    if sha(f.read_bytes())!=a.ffmpeg_sha or sha(c.read_bytes())!=a.candidate_sha:raise ValueError('binary hash')
    if not run([f,'-version'],b'').startswith(b'ffmpeg version 9.1 '):raise ValueError('reference version')
    cases=[]
    for n in (1,2):
        codec=f'mpeg{n}video'
        for kind,w,h in [('flat',16,16),('external-ac',32,32),('frozen-external-ac',32,32),('escape-noise',80,64),('escape-large',256,256)]:
            if kind.startswith('escape'):
                rng=random.Random(3107)
                raw=bytes(rng.randrange(256) for _ in range(w*h*3//2))
                data=run([c,'video-encode',codec,'yuv420p',w,h],raw)
            elif kind=='frozen-external-ac':
                data=(Path(__file__).parent/'fixtures'/f'wave13-intra-ac.m{n}v').read_bytes()
            else:
                def plane(k,W,H):
                    return bytes(90+k*30+(round(2*math.cos(((x%8)*2+1)*math.pi/16))+(x//8+y//8)%4 if kind=='external-ac' else 0) for y in range(H) for x in range(W))
                raw=plane(0,w,h)+plane(1,w//2,h//2)+plane(2,w//2,h//2)
                data=run([f,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:0','-frames:v','1','-q:v','2','-slices',h//16,'-threads','1','-c:v',codec,'-f',codec,'pipe:1'],raw)
            oracle=run([f,'-v','error','-xerror','-err_detect','explode','-f','mpegvideo','-i','pipe:0','-threads','1','-c:v','rawvideo','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],data)
            try:result=run([c,'video-decode',codec,'yuv420p',w,h],data)
            except ValueError as exc:raise ValueError((codec,kind,w,h)) from exc
            if len(result)!=len(oracle) or len(result)!=w*h*3//2:raise ValueError('picture extent')
            peak=max(abs(x-y) for x,y in zip(result,oracle))
            if peak>(0 if kind=='flat' else 2):raise ValueError((codec,kind,peak))
            cases.append(dict(codec=codec,kind=kind,width=w,height=h,peak_error=peak,coded_sha256=sha(data),decoded_sha256=sha(result),oracle_sha256=sha(oracle)))
    print(json.dumps(dict(result='PASS',profile='I-frame table-zero short VLCs and escape; one slice per macroblock row',passed=len(cases),cases=cases,ffmpeg_sha256=a.ffmpeg_sha,candidate_sha256=a.candidate_sha),indent=2))
if __name__=='__main__':main()
