#!/usr/bin/env python3
"""Compare every reconstructed plane of persistent HEVC Main10 I/P against signed-source FFmpeg 9.1."""
import argparse,json,struct,tempfile
from pathlib import Path
from check_h264_sequence11 import require,sha,run,sample

def pack(aus): return b''.join(struct.pack('>I',len(au))+au for au in aus)

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe','fixture-generator'):
        p.add_argument('--'+n,type=Path,required=True)
        p.add_argument('--'+n+'-sha',default='51ed6e2755d9e0a99607670e0783784be02bde417c933e7fc41ec5693b450983' if n=='fixture-generator' else None,required=n!='fixture-generator')
    a=p.parse_args()
    bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe','fixture_generator')}
    pins={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,v in pins.items():
        pin=getattr(a,n+'_sha');require(pin is None or v==pin,'binary SHA mismatch: '+n)
    for n in ('ffmpeg','ffprobe'):require(run([bins[n],'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference')
    fm,ff,fp,gen=bins.values();cases=[]
    with tempfile.TemporaryDirectory() as td:
        path=Path(td)/'sample.hevc'
        def make(w,h,count,static,options):
            extent=w*h*3
            raw=b''.join(struct.pack('<H',512) * (extent//2) if static else b''.join(struct.pack('<H',v*4+(j+i)%4) for j,v in enumerate(sample(w,h,i))) for i in range(count))
            coded=run([gen,'-v','error','-f','rawvideo','-pix_fmt','yuv420p10le','-s',f'{w}x{h}','-r','25','-i','pipe:','-c:v','libx265','-preset','ultrafast','-profile:v','main10','-x265-params','keyint=90:scenecut=0:bframes=0:ref=1:weightp=0:repeat-headers=1:frame-threads=1:pools=none:wpp=0:slices=1:log-level=error'+options,'-f','hevc','pipe:'],raw)
            path.write_bytes(coded);probe=json.loads(run([fp,'-v','error','-f','hevc','-show_packets','-show_streams','-of','json',path]))
            aus=[coded[int(x['pos']):int(x['pos'])+int(x['size'])] for x in probe['packets']]
            require(len(aus)==count and b''.join(aus)==coded,'incomplete input splitting')
            return coded,aus,probe
        for w,h,count,static in ((32,32,3,True),(96,64,9,False),(160,96,12,False),(320,240,16,False)):
            coded,aus,probe=make(w,h,count,static,'')
            s=probe['streams'][0]
            require((s['profile'],s['width'],s['height'],s['pix_fmt'],s['has_b_frames'])==('Main 10',w,h,'yuv420p10le',0),'wrong source profile')
            require('K' in probe['packets'][0]['flags'] and all('K' not in x['flags'] for x in probe['packets'][1:]),'expected IDR followed by P frames')
            ref=run([ff,'-v','error','-xerror','-threads','1','-f','hevc','-i',path,'-pix_fmt','yuv420p10le','-f','rawvideo','-threads','1','pipe:'])
            got=run([fm,'hevc-main10-sequence-decode',w,h,count],pack(aus))
            require(len(ref)==count*w*h*3 and got==ref,f'{w}x{h} reconstructed frame mismatch')
            cases.append(dict(producer='x265',width=w,height=h,frames=count,bitstream_sha=sha(coded),planes_sha=sha(ref)))
            for invalid in (aus[1:2],[aus[0],aus[1],aus[1]],[aus[0],aus[2]],[aus[0],aus[0]]):
                run([fm,'hevc-main10-sequence-decode',w,h,len(invalid)],pack(invalid),False)
            run([fm,'hevc-main10-sequence-decode',w,h,count],pack(aus)+b'!',False)
        _,aus,_=make(96,64,7,False,':bframes=2')
        run([fm,'hevc-main10-sequence-decode',96,64,7],pack(aus),False)
    print(json.dumps({'profile':'HEVC Main10 consecutive single-reference IDR/P, 10-bit 420','binary_sha256':pins,'positive_cases':cases,'negative_cases':len(cases)*5+1},indent=2))
if __name__=='__main__':main()
