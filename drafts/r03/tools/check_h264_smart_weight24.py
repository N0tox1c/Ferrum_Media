#!/usr/bin/env python3
"""Verify x264 smart weighted two-picture/four-entry Main/High P decode."""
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
                    p=subprocess.run(list(map(str,[gen,'-v','info','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:','-c:v','libx264','-threads','1','-profile:v',profile,'-level','3.1','-x264-params',f'cabac=1:ref={refs}:bframes=0:keyint={keyint}:min-keyint={keyint}:scenecut=0:slices=1:weightp=2:aud=0:repeat-headers=1','-f','h264','pipe:'])),input=raw,capture_output=True,check=True,timeout=60)
                    path.write_bytes(p.stdout)
                    packets=json.loads(run([fp,'-v','error','-f','h264','-show_packets','-of','json',path]))['packets']
                    aus=[p.stdout[int(x['pos']):int(x['pos'])+int(x['size'])] for x in packets]
                    require(len(aus)==count and b''.join(aus)==p.stdout,'incomplete Annex-B packets')
                    return aus,p.stderr
                aus,log=encode(2)
                m=re.search(rb'ref P L0:\s*([\d.]+)%\s*([\d.]+)%\s*([\d.]+)%\s*([\d.]+)%',log)
                require(m and float(m[2])>0 and float(m[4])>0,'smart weighted duplicate and older reference not both used')
                trace=subprocess.run([str(gen),'-hide_banner','-v','info','-i',str(path),'-c:v','copy','-bsf:v','trace_headers','-f','null','-'],capture_output=True,timeout=60)
                require(trace.returncode==0,'independent producer header trace failed')
                # Qualify actual reordered four-entry lists with explicitly
                # weighted L0[1], not simply an advertised PPS flag.
                slices=re.split(rb'Slice Header',trace.stderr)
                marked=sum(bool(re.search(rb'luma_weight_l0_flag\[1\].*= 1\s*$',sl,re.M) and re.search(rb'ref_pic_list_modification_flag_l0.*= 1\s*$',sl,re.M) and re.search(rb'num_ref_idx_l0_active_minus1.*= 3\s*$',sl,re.M)) for sl in slices[1:])
                require(marked>0,'no reordered explicitly weighted four-entry tables')
                ref=run([ff,'-v','error','-xerror','-threads','1','-f','h264','-i',path,'-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:'])
                got=run([fm,'h264-sequence-decode',w,h,count],pack(aus))
                require(got==ref and len(ref)==w*h*3//2*count,'plane mismatch')
                cases.append(dict(profile=profile,width=w,height=h,frames=count,idr_interval=keyint,second_list_entry_pct=float(m[2]),older_fourth_entry_pct=float(m[4]),smart_reordered_four_entry_tables=marked,bitstream_sha=sha(b''.join(aus)),planes_sha=sha(ref)))
                wider,_=encode(3)
                for bad in [wider,[aus[0],aus[2]],aus[1:]]:
                    run([fm,'h264-sequence-decode',w,h,len(bad)],pack(bad),False);negative+=1
    print(json.dumps(dict(profile='h264-cabac-smart-weighted-reference-list',binary_sha256=pins,positive_cases=cases,negative_cases=negative),indent=2))
if __name__=='__main__':main()
