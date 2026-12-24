#!/usr/bin/env python3
"""Verify weighted two-reference Main/High P decoding with actual second-reference use."""
import argparse, json, re, subprocess, tempfile
from pathlib import Path
from check_h264_sequence11 import require, sha, run, sample
from check_h264_cabac_sequence14 import pack

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    names=('candidate','ffmpeg','ffprobe','producer')
    for n in names:
        parser.add_argument('--'+n,required=True,type=Path)
        parser.add_argument('--'+n+'-sha',required=True)
    a=parser.parse_args()
    fm,ff,fp,gen=bins=[getattr(a,n).resolve(strict=True) for n in names]
    pins=dict(zip(names,(sha(b.read_bytes()) for b in bins)))
    for n in names: require(pins[n]==getattr(a,n+'_sha'),'binary SHA mismatch: '+n)
    for n,b in [('ffmpeg',ff),('ffprobe',fp)]:require(run([b,'-version']).startswith((n+' version 9.1 ').encode()),'wrong oracle')
    cases=[]; negative=0
    with tempfile.TemporaryDirectory() as td:
        path=Path(td)/'sample.h264'
        for profile in ('main','high'):
            for w,h,count,keyint in [(96,64,18,8),(160,96,32,32)]:
                raw=b''.join(bytes(min(235,v+i*3) if j<w*h else min(240,v+i) for j,v in enumerate(sample(w,h,((i%2)*18+i//12)))) for i in range(count))
                def encode(refs):
                    p=subprocess.run(list(map(str,[gen,'-v','info','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:','-c:v','libx264','-threads','1','-profile:v',profile,'-level','3.1','-x264-params',f'cabac=1:ref={refs}:bframes=0:keyint={keyint}:min-keyint={keyint}:scenecut=0:slices=1:weightp=1:aud=0:repeat-headers=1','-f','h264','pipe:'])),input=raw,capture_output=True,check=True,timeout=60)
                    path.write_bytes(p.stdout)
                    packets=json.loads(run([fp,'-v','error','-f','h264','-show_packets','-of','json',path]))['packets']
                    aus=[p.stdout[int(x['pos']):int(x['pos'])+int(x['size'])] for x in packets]
                    require(len(aus)==count and b''.join(aus)==p.stdout,'incomplete Annex-B packets')
                    return aus,p.stderr
                aus,log=encode(2)
                m=re.search(rb'ref P L0:\s*[\d.]+%\s*([\d.]+)%',log)
                require(m and float(m[1])>0,'second L0 reference never used by encoder')
                trace=subprocess.run([str(gen),'-hide_banner','-v','info','-i',str(path),'-c:v','copy','-bsf:v','trace_headers','-f','null','-'],capture_output=True,timeout=60)
                require(trace.returncode==0,'independent producer header trace failed')
                # A single P slice must have both an explicit L0[0] weight and an
                # L0[1] table entry. The latter is typically default in x264.
                slices=re.split(rb'Slice Header',trace.stderr)
                marked=sum(bool(re.search(rb'luma_weight_l0_flag\[0\].*= 1\s*$',sl,re.M) and re.search(rb'luma_weight_l0_flag\[1\].*= 0\s*$',sl,re.M) and re.search(rb'chroma_weight_l0_flag\[1\].*= 0\s*$',sl,re.M)) for sl in slices[1:])
                require(marked>0,'no weighted two-entry reference tables with default second weights')
                ref=run([ff,'-v','error','-xerror','-threads','1','-f','h264','-i',path,'-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:'])
                got=run([fm,'h264-sequence-decode',w,h,count],pack(aus))
                require(got==ref and len(ref)==w*h*3//2*count,'plane mismatch')
                cases.append(dict(profile=profile,width=w,height=h,frames=count,idr_interval=keyint,second_reference_pct=float(m[1]),weighted_two_entry_tables=marked,bitstream_sha=sha(b''.join(aus)),planes_sha=sha(ref)))
                wider,_=encode(3)
                for bad in [wider,[aus[0],aus[2]],aus[1:]]:
                    run([fm,'h264-sequence-decode',w,h,len(bad)],pack(bad),False);negative+=1
    print(json.dumps(dict(profile='h264-cabac-weighted-first-default-second-short-term-references',binary_sha256=pins,positive_cases=cases,negative_cases=negative),indent=2))
if __name__=='__main__':main()
