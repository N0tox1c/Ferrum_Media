#!/usr/bin/env python3
"""Compare persistent weighted H.264 Main/High CABAC I/P decode to pinned FFmpeg."""
import argparse,json,struct,tempfile
from pathlib import Path
from check_h264_sequence11 import require,sha,run,sample
def pack(aus): return b''.join(struct.pack('>I',len(au))+au for au in aus)
def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe','producer'):
        p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
    a=p.parse_args()
    bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe','producer')}
    pins={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,v in pins.items(): require(v==getattr(a,n+'_sha'),'binary SHA mismatch: '+n)
    for n in ('ffmpeg','ffprobe'):require(run([bins[n],'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference')
    fm,ff,fp,gen=bins.values();cases=[]
    with tempfile.TemporaryDirectory() as td:
        path=Path(td)/'sample.h264'
        for profile in ('main','high'):
            for w,h,count,static in ((32,32,12,True),(94,66,18,False),(318,234,24,False)):
                extent=w*h*3//2
                base=sample(w,h,0)
                # Slowly fading stationary image ensures actual reference weights,
                # not merely weighted_pred_flag set with identity/default tables.
                raw=b''.join(bytes(max(16,min(235,v+t*3)) if j<w*h else max(16,min(240,v+t)) for j,v in enumerate(base)) for t in range(count))
                coded=run([gen,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:','-c:v','libx264','-threads','1','-profile:v',profile,'-level','3.1','-x264-params','cabac=1:ref=1:bframes=0:keyint=8:min-keyint=8:scenecut=0:slices=1:weightp=1:aud=0:repeat-headers=1','-f','h264','pipe:'],raw)
                path.write_bytes(coded);probe=json.loads(run([fp,'-v','error','-f','h264','-show_packets','-show_streams','-of','json',path]))
                packets=probe['packets'];s=probe['streams'][0]
                require(len(packets)==count and (s['profile'],s['width'],s['height'],s['pix_fmt'],s['has_b_frames'])==(profile.title(),w,h,'yuv420p',0),'wrong source profile')
                aus=[coded[int(x['pos']):int(x['pos'])+int(x['size'])] for x in packets]
                require(b''.join(aus)==coded and 'K' not in packets[1]['flags'],'non-predictive or incomplete fixture')
                import subprocess,re
                trace=subprocess.run([str(gen),'-hide_banner','-v','info','-i',str(path),'-c:v','copy','-bsf:v','trace_headers','-f','null','-'],capture_output=True,timeout=60)
                require(trace.returncode==0,'independent producer header trace failed')
                marked=len(re.findall(rb'luma_weight_l0_flag\[0\].*= 1\s*$',trace.stderr,re.M))
                require(marked>0,'no explicitly weighted luma predictions')
                ref=run([ff,'-v','error','-xerror','-threads','1','-f','h264','-i',path,'-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:'])
                got=run([fm,'h264-sequence-decode',w,h,count],pack(aus))
                require(len(ref)==count*extent and got==ref,f'{profile} {w}x{h} reconstructed frame mismatch')
                cases.append(dict(producer="x264",profile=profile,width=w,height=h,frames=count,explicit_luma_weight_flags=marked,bitstream_sha=sha(coded),planes_sha=sha(ref)))
                run([fm,'h264-sequence-decode',w,h,1],pack(aus[1:2]),False)
                run([fm,'h264-sequence-decode',w,h,3],pack([aus[0],aus[1],aus[1]]),False)
                run([fm,'h264-sequence-decode',w,h,count],pack(aus)+b'\0',False)
                run([fm,'h264-sequence-decode',w-2,h,count],pack(aus),False)
    print(json.dumps({'profile':'h264-main-high-cabac-weighted-I-P','binary_sha256':pins,'positive_cases':cases,'negative_cases':len(cases)*4},indent=2))
if __name__=='__main__':main()
