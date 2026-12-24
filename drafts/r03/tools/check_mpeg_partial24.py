#!/usr/bin/env python3
"""MPEG1/2 progressive I/P non-macroblock-aligned even picture extents."""
import argparse,json,subprocess
from pathlib import Path
from check_mpeg_residual21 import run,sha,pack
from check_mpeg_gop23 import split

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
    for codec in ('mpeg1video','mpeg2video'):
        for w,h in [(18,18),(30,48),(64,50),(94,66)]:
            n=4
            def frame(t):
                return bytes(30+((x*3+y*2+t*6+k*17)%180) for k,(ww,hh) in enumerate([(w,h),(w//2,h//2),(w//2,h//2)]) for y in range(hh) for x in range(ww))
            raw=b''.join(frame(t) for t in range(n))
            data=run([g,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:0','-frames:v',n,'-q:v','5','-slices',(h+15)//16,'-threads','1','-g','12','-bf','0','-motion_est','0','-sc_threshold','1000000000','-c:v',codec,'-f',codec,'pipe:1'],raw)
            rec=split(data)
            assert len(rec)==n
            args=[c,'mpeg-packet-sequence-decode',codec,w,h,n]
            out=run(args,pack(rec))
            ref=run([f,'-v','error','-xerror','-err_detect','explode','-f','mpegvideo','-i','pipe:0','-threads','1','-c:v','rawvideo','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],data)
            assert len(out)==len(ref)==w*h*3//2*n
            peak=max(abs(i-j) for i,j in zip(out,ref))
            if peak>2:raise ValueError((codec,w,h,peak))
            cases.append(dict(codec=codec,width=w,height=h,kind='cropped-ip',frames=n,max_abs_error=peak,coded_sha256=sha(data),candidate_raw_sha256=sha(out),reference_raw_sha256=sha(ref)))
            intra=run([c,'video-decode',codec,'yuv420p',w,h],rec[0])
            assert len(intra)==w*h*3//2 and intra==out[:len(intra)]
            cases.append(dict(codec=codec,width=w,height=h,kind='single-i-provider',frames=1,max_abs_error=max(abs(i-j) for i,j in zip(intra,ref)),coded_sha256=sha(rec[0]),candidate_raw_sha256=sha(intra),reference_raw_sha256=sha(ref[:len(intra)])))
            for ww,hh in ((w+2,h),(w,h+1)):
                r=subprocess.run(list(map(str,[c,'mpeg-packet-sequence-decode',codec,ww,hh,n])),input=pack(rec),capture_output=True,timeout=60)
                if r.returncode==0 or r.stdout:raise ValueError('wrong dimensions accepted')
                rejected.append(f'{codec}:{w}x{h}:as-{ww}x{hh}')
        # Default encoder motion search on a translated textured clip;
        # partial macroblocks at both right and bottom edges.
        w,h,n=94,66,4
        def moving(t):
            return bytes(30+(((x+t*4)*3+y*2+((x+t*4)//8)*7+k*17)%180) for k,(ww,hh) in enumerate([(w,h),(w//2,h//2),(w//2,h//2)]) for y in range(hh) for x in range(ww))
        data=run([g,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:0','-frames:v',n,'-q:v','5','-slices',(h+15)//16,'-threads','1','-g','12','-bf','0','-sc_threshold','1000000000','-c:v',codec,'-f',codec,'pipe:1'],b''.join(moving(t) for t in range(n)))
        rec=split(data);assert len(rec)==n
        out=run([c,'mpeg-packet-sequence-decode',codec,w,h,n],pack(rec))
        ref=run([f,'-v','error','-xerror','-err_detect','explode','-f','mpegvideo','-i','pipe:0','-threads','1','-c:v','rawvideo','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],data)
        assert len(out)==len(ref)==w*h*3//2*n
        peak=max(abs(i-j) for i,j in zip(out,ref))
        if peak>2:raise ValueError((codec,'motion-search',peak))
        cases.append(dict(codec=codec,width=w,height=h,kind='cropped-ip-motion-search',frames=n,max_abs_error=peak,coded_sha256=sha(data),candidate_raw_sha256=sha(out),reference_raw_sha256=sha(ref)))
    print(json.dumps(dict(result='PASS',passed=len(cases),cases=cases,rejected=rejected,ffmpeg_sha256=a.ffmpeg_sha,fixture_generator_sha256=a.fixture_generator_sha,candidate_sha256=a.candidate_sha),indent=2))
if __name__=='__main__':main()
