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
        def make(w,h,count,static,options,depth):
            fmt='yuv420p10le' if depth==10 else 'yuv420p'; profile='main10' if depth==10 else 'main'
            extent=w*h*3//2*(2 if depth==10 else 1)
            raw=b''.join((struct.pack('<H',512)*(extent//2) if static else b''.join(struct.pack('<H',v*4+(j+i)%4) for j,v in enumerate(sample(w,h,i)))) if depth==10 else (bytes([128])*extent if static else sample(w,h,i)) for i in range(count))
            coded=run([gen,'-v','error','-f','rawvideo','-pix_fmt',fmt,'-s',f'{w}x{h}','-r','25','-i','pipe:','-c:v','libx265','-preset','ultrafast','-profile:v',profile,'-x265-params','keyint=90:min-cu-size=8:scenecut=0:bframes=0:ref=1:weightp=0:repeat-headers=1:frame-threads=1:pools=none:wpp=0:slices=1:log-level=error'+options,'-f','hevc','pipe:'],raw)
            path.write_bytes(coded);probe=json.loads(run([fp,'-v','error','-f','hevc','-show_packets','-show_streams','-of','json',path]))
            aus=[coded[int(x['pos']):int(x['pos'])+int(x['size'])] for x in probe['packets']]
            require(len(aus)==count and b''.join(aus)==coded,'incomplete input splitting')
            return coded,aus,probe
        for w,h,count,static,depth in ((30,26,3,True,8),(94,66,9,False,8),(158,98,12,False,10),(318,234,16,False,10)):
            fmt='yuv420p10le' if depth==10 else 'yuv420p'; cmd='hevc-main10-sequence-decode' if depth==10 else 'hevc-sequence-decode'
            coded,aus,probe=make(w,h,count,static,'',depth)
            s=probe['streams'][0]
            require((s['profile'],s['width'],s['height'],s['pix_fmt'],s['has_b_frames'])==('Main 10' if depth==10 else 'Main',w,h,fmt,0),'wrong source profile')
            require((s['coded_width'],s['coded_height'])==((w+7)//8*8,(h+7)//8*8),'expected actual conformance cropping')
            require('K' in probe['packets'][0]['flags'] and all('K' not in x['flags'] for x in probe['packets'][1:]),'expected IDR followed by P frames')
            ref=run([ff,'-v','error','-xerror','-threads','1','-f','hevc','-i',path,'-pix_fmt',fmt,'-f','rawvideo','-threads','1','pipe:'])
            got=run([fm,cmd,w,h,count],pack(aus))
            require(len(ref)==count*w*h*3//2*(2 if depth==10 else 1) and got==ref,f'{w}x{h} reconstructed frame mismatch')
            cases.append(dict(producer='x265',width=w,height=h,depth=depth,frames=count,bitstream_sha=sha(coded),planes_sha=sha(ref)))
            for invalid in (aus[1:2],[aus[0],aus[1],aus[1]],[aus[0],aus[2]],[aus[0],aus[0]]):
                run([fm,cmd,w,h,len(invalid)],pack(invalid),False)
            run([fm,cmd,w,h,count],pack(aus)+b'!',False)
        _,aus,_=make(96,64,7,False,':bframes=2',10)
        run([fm,'hevc-main10-sequence-decode',96,64,7],pack(aus),False)
    print(json.dumps({'profile':'HEVC Main/Main10 cropped consecutive single-reference IDR/P, native 420','binary_sha256':pins,'positive_cases':cases,'negative_cases':len(cases)*5+1},indent=2))
if __name__=='__main__':main()
