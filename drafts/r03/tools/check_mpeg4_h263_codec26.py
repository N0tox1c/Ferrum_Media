#!/usr/bin/env python3
"""Independent MPEG4 Part2 and H263 I-picture encode/decode fixture."""
import argparse,json,math,random,subprocess
from pathlib import Path
from check_mpeg_residual21 import run,sha

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('ffmpeg','fixture-generator','candidate'):
        p.add_argument('--'+n,type=Path,required=True)
        p.add_argument('--'+n+'-sha',required=True)
    a=p.parse_args()
    f,g,c=[i.resolve() for i in (a.ffmpeg,a.fixture_generator,a.candidate)]
    for v,h in ((f,a.ffmpeg_sha),(g,a.fixture_generator_sha),(c,a.candidate_sha)):
        if sha(v.read_bytes())!=h:raise ValueError('binary hash mismatch')
    if not run([f,'-version']).startswith(b'ffmpeg version 9.1 '):raise ValueError('reference version')
    cases=[];rejected=[]
    for codec,w,h in [('mpeg4',64,48),('mpeg4',128,96),('h263',128,96),('h263',176,144),('h263',352,288)]:
        fmt='m4v' if codec=='mpeg4' else 'h263'
        dec=[c,'video-decode',codec,'yuv420p',w,h]
        enc=[c,'video-encode',codec,'yuv420p',w,h]
        ref=[f,'-v','error','-xerror','-err_detect','explode','-f',fmt,'-i','pipe:0','-threads','1','-c:v','rawvideo','-pix_fmt','yuv420p','-f','rawvideo','pipe:1']
        gen=[g,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:0','-frames:v',1,'-q:v','5','-threads','1','-c:v',codec,'-bf',0,'-f',fmt,'pipe:1']
        for kind in ('flat','texture','noise'):
            rng=random.Random(26)
            raw=bytes([80])*(w*h)+bytes([128])*(w*h//2) if kind=='flat' else bytes(32+((x*3+y*2+k*17)%180) if kind=='texture' else rng.randrange(16,235) for k,(ww,hh) in enumerate([(w,h),(w//2,h//2),(w//2,h//2)]) for y in range(hh) for x in range(ww))
            for direction,data in [('external-decode',run(gen,raw)),('native-encode',run(enc,raw))]:
                other=run(ref,data);own=run(dec,data)
                if len(other)!=len(own) or len(own)!=len(raw):raise ValueError('reconstructed extent')
                peak=max(abs(i-j) for i,j in zip(own,other))
                mse=sum((i-j)**2 for i,j in zip(raw,other))/len(raw)
                psnr=None if mse==0 else 10*math.log10(255**2/mse)
                if peak>1 or (kind=='flat' and mse!=0) or (kind!='flat' and psnr<25.0):
                    raise ValueError((codec,w,h,kind,direction,peak,psnr))
                cases.append(dict(codec=codec,width=w,height=h,kind=kind,direction=direction,coded_bytes=len(data),
                    max_abs_decoder_error=peak,psnr_db=psnr,source_sha256=sha(raw),coded_sha256=sha(data),
                    candidate_raw_sha256=sha(own),reference_raw_sha256=sha(other)))
            if kind=='flat':
                # Valid intra packet retained for malformed geometry/extent probes.
                anchor=data
        def reject(label,args,data):
            r=subprocess.run(list(map(str,args)),input=data,capture_output=True,timeout=60)
            if r.returncode==0 or r.stdout:raise ValueError((codec,label,'unexpected acceptance'))
            rejected.append(f'{codec}:{w}x{h}:{label}')
        reject('merged-pictures',dec,anchor+anchor)
        reject('truncated',dec,anchor[:len(anchor)//4])
        reject('wrong-geometry',[c,'video-decode',codec,'yuv420p',w+16,h],anchor)
        reject('short-source',enc,bytes(w*h*3//2-1))
        if codec=='mpeg4':
            pos=anchor.index(bytes.fromhex('000001b6'))+4
            bad=bytearray(anchor);bad[pos]|=0x40
        else:
            bad=bytearray(anchor);bad[4]|=2
        reject('predictive-as-intra',dec,bad)
    print(json.dumps(dict(result='PASS',passed=len(cases),cases=cases,rejected=rejected,ffmpeg_sha256=a.ffmpeg_sha,
        fixture_generator_sha256=a.fixture_generator_sha,candidate_sha256=a.candidate_sha),indent=2))
if __name__=='__main__':main()
