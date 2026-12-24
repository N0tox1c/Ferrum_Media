#!/usr/bin/env python3
"""Compare multi-slice persistent H.264 Main/High CABAC I/P decode to pinned FFmpeg."""
import argparse,json,struct,tempfile,re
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
    fm,ff,fp,gen=bins.values();cases=[];rejects=0
    with tempfile.TemporaryDirectory() as td:
        path=Path(td)/'sample.h264'
        for profile in ('main','high'):
            for w,h,count,static,slices in ((32,32,12,True,2),(94,66,18,False,3),(318,234,24,False,4)):
                extent=w*h*3//2;raw=b''.join(bytes([128])*extent if static else sample(w,h,i) for i in range(count))
                coded=run([gen,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:','-c:v','libx264','-threads','1','-profile:v',profile,'-level','3.1','-x264-params',f'cabac=1:ref=1:bframes=0:keyint=8:min-keyint=8:scenecut=0:slices={slices}:weightp=0:aud=0:repeat-headers=1','-f','h264','pipe:'],raw)
                path.write_bytes(coded);probe=json.loads(run([fp,'-v','error','-f','h264','-show_packets','-show_streams','-of','json',path]))
                packets=probe['packets'];s=probe['streams'][0]
                require(len(packets)==count and (s['profile'],s['width'],s['height'],s['pix_fmt'],s['has_b_frames'])==(profile.title(),w,h,'yuv420p',0),'wrong source profile')
                aus=[coded[int(x['pos']):int(x['pos'])+int(x['size'])] for x in packets]
                require(b''.join(aus)==coded and 'K' not in packets[1]['flags'],'non-predictive or incomplete fixture')
                def nal_units(au):
                    starts=list(re.finditer(b'\x00\x00(?:\x00)?\x01',au))
                    return [(au[m.end()]&31,au[m.start():starts[j+1].start() if j+1<len(starts) else len(au)]) for j,m in enumerate(starts)]
                require(all(sum(t in (1,5) for t,_ in nal_units(au))==slices for au in aus),'expected real multiple slices')
                ref=run([ff,'-v','error','-xerror','-threads','1','-f','h264','-i',path,'-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:'])
                got=run([fm,'h264-sequence-decode',w,h,count],pack(aus))
                require(len(ref)==count*extent and got==ref,f'{profile} {w}x{h} reconstructed frame mismatch')
                cases.append(dict(producer="x264",profile=profile,width=w,height=h,frames=count,slices_per_picture=slices,bitstream_sha=sha(coded),planes_sha=sha(ref)))
                run([fm,'h264-sequence-decode',w,h,1],pack(aus[1:2]),False)
                run([fm,'h264-sequence-decode',w,h,3],pack([aus[0],aus[1],aus[1]]),False)
                run([fm,'h264-sequence-decode',w,h,count],pack(aus)+b'\0',False)
                run([fm,'h264-sequence-decode',w-2,h,count],pack(aus),False)
                # Omit the first/middle slice or duplicate, to exercise both
                # header ordering and the backend's contiguous coverage gate.
                parts=nal_units(aus[1]);vcl=[i for i,(t,_) in enumerate(parts) if t==1]
                for missing in sorted(set((vcl[0],vcl[-1],vcl[len(vcl)//2]))):
                    broken=b''.join(b for i,(_,b) in enumerate(parts) if i!=missing)
                    run([fm,'h264-sequence-decode',w,h,2],pack([aus[0],broken]),False);rejects+=1
                duplicate=b''.join(b+b if i==vcl[0] else b for i,(_,b) in enumerate(parts))
                run([fm,'h264-sequence-decode',w,h,2],pack([aus[0],duplicate]),False);rejects+=5
    print(json.dumps({'profile':'h264-main-high-cabac-multislice-I-P','binary_sha256':pins,'positive_cases':cases,'negative_cases':rejects},indent=2))
if __name__=='__main__':main()
