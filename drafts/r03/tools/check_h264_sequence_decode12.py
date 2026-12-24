#!/usr/bin/env python3
"""Compare persistent H.264 I/P decode to pinned FFmpeg, two independent producers."""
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
        for producer in ('ferrum','x264'):
            for w,h,count,static in ((32,32,12,True),(96,64,18,False),(320,240,32,False)):
                extent=w*h*3//2;raw=b''.join(bytes([128])*extent if static else sample(w,h,i) for i in range(count))
                coded=run([fm,'h264-sequence-encode',w,h,count],raw) if producer=='ferrum' else run([gen,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:','-c:v','libx264','-threads','1','-profile:v','baseline','-level','3.1','-x264-params','ref=1:bframes=0:keyint=8:min-keyint=8:scenecut=0:slices=1:weightp=0:aud=0:repeat-headers=1','-f','h264','pipe:'],raw)
                path.write_bytes(coded);probe=json.loads(run([fp,'-v','error','-f','h264','-show_packets','-show_streams','-of','json',path]))
                packets=probe['packets'];s=probe['streams'][0]
                require(len(packets)==count and (s['profile'],s['width'],s['height'],s['pix_fmt'],s['has_b_frames'])==('Constrained Baseline',w,h,'yuv420p',0),'wrong source profile')
                aus=[coded[int(x['pos']):int(x['pos'])+int(x['size'])] for x in packets]
                require(b''.join(aus)==coded and 'K' not in packets[1]['flags'],'non-predictive or incomplete fixture')
                ref=run([ff,'-v','error','-xerror','-threads','1','-f','h264','-i',path,'-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:'])
                got=run([fm,'h264-sequence-decode',w,h,count],pack(aus))
                require(len(ref)==count*extent and got==ref,f'{producer} {w}x{h} reconstructed frame mismatch')
                cases.append(dict(producer=producer,width=w,height=h,frames=count,bitstream_sha=sha(coded),planes_sha=sha(ref)))
                run([fm,'h264-sequence-decode',w,h,1],pack(aus[1:2]),False)
                run([fm,'h264-sequence-decode',w,h,3],pack([aus[0],aus[1],aus[1]]),False)
                run([fm,'h264-sequence-decode',w,h,count],pack(aus)+b'\0',False)
        # Independently produced but deliberately out-of-profile streams must
        # not be silently decoded into the bounded default-color I420 contract.
        forbidden=[]
        for name,w,h,profile,settings,extra in (
            ('two-references',64,64,'baseline','ref=2:bframes=0',[]),
            ('two-slices',64,64,'baseline','ref=1:bframes=0:slices=2',[]),
            ('weighted-pred-two-references',64,64,'main','ref=2:bframes=0:cabac=1:weightp=2',[]),
            ('b-frames',64,64,'main','ref=1:bframes=2',[]),
            ('cropped',62,62,'baseline','ref=1:bframes=0',[]),
            ('color-metadata',64,64,'baseline','ref=1:bframes=0',['-colorspace','bt709','-color_primaries','bt709','-color_trc','bt709']),
        ):
            raw=b''.join(sample(w,h,t) for t in range(5))
            coded=run([gen,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:','-c:v','libx264','-threads','1','-profile:v',profile,'-level','3.1','-x264-params',settings,*extra,'-f','h264','pipe:'],raw)
            path.write_bytes(coded);packets=json.loads(run([fp,'-v','error','-f','h264','-show_packets','-of','json',path]))['packets']
            require(len(packets)==5,'bad rejected source fixture')
            au=coded[:int(packets[0]['size'])]
            if name=='weighted-pred-two-references':
                # IDR and first P are valid now: only the subsequent P can have
                # two active L0 references. Assert the admitted prefix first.
                aus=[coded[int(x['pos']):int(x['pos'])+int(x['size'])] for x in packets]
                require(b''.join(aus)==coded,'incomplete weighted fixture')
                require(len(run([fm,'h264-sequence-decode',64,64,2],pack(aus[:2])))==2*64*64*3//2,'weighted single-ref prefix rejected')
                run([fm,'h264-sequence-decode',64,64,3],pack(aus[:3]),False)
            else:
                run([fm,'h264-sequence-decode',64,64,1],pack([au]),False)
            forbidden.append(name)
    print(json.dumps({'profile':'h264-constrained-baseline-I-P','binary_sha256':pins,'positive_cases':cases,'negative_cases':len(cases)*3+len(forbidden),'rejected_profiles':forbidden},indent=2))
if __name__=='__main__':main()
