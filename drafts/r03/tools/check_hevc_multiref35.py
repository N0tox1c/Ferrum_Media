#!/usr/bin/env python3
"""Compare every reconstructed plane of persistent HEVC I/P against signed-source FFmpeg 9.1."""
import argparse,json,struct,tempfile
from pathlib import Path
from check_h264_sequence11 import require,sha,run,sample

def pack(aus): return b''.join(struct.pack('>I',len(au))+au for au in aus)

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe','fixture-generator'):
        p.add_argument('--'+n,type=Path,required=True)
        p.add_argument('--'+n+'-sha',required=n!='fixture-generator')
    a=p.parse_args()
    bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe','fixture_generator')}
    pins={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,v in pins.items():
        pin=getattr(a,n+'_sha');require(pin is None or v==pin,'binary SHA mismatch: '+n)
    for n in ('ffmpeg','ffprobe'):require(run([bins[n],'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference')
    fm,ff,fp,gen=bins.values();cases=[]
    with tempfile.TemporaryDirectory() as td:
        path=Path(td)/'sample.hevc'
        import subprocess,re
        negative=0
        for profile in ('main','main10'):
            fmt='yuv420p' if profile=='main' else 'yuv420p10le'
            cmd='hevc-multiref-decode' if profile=='main' else 'hevc-main10-multiref-decode'
            for w,h,count in [(64,48,10),(96,64,13),(128,96,19)]:
                raw8=b''.join(bytes(min(235,max(16,v+((i%5)-2)*12)) for v in sample(w,h,i)) for i in range(count))
                raw=raw8 if profile=='main' else b''.join(struct.pack('<H',(v<<2)|(j%4)) for j,v in enumerate(raw8))
                def make(refs,weighted,bframes=0):
                    coded=run([gen,'-v','error','-f','rawvideo','-pix_fmt',fmt,'-s',f'{w}x{h}','-r','25','-i','pipe:','-c:v','libx265','-preset','medium','-profile:v',profile,'-x265-params',f'keyint=90:scenecut=0:bframes={bframes}:ref={refs}:weightp={weighted}:repeat-headers=1:frame-threads=1:pools=none:wpp=0:slices=1:log-level=error','-f','hevc','pipe:'],raw)
                    path.write_bytes(coded);probe=json.loads(run([fp,'-v','error','-f','hevc','-show_packets','-show_streams','-of','json',path]))
                    aus=[coded[int(x['pos']):int(x['pos'])+int(x['size'])] for x in probe['packets']]
                    require(len(aus)==count and b''.join(aus)==coded,'incomplete input splitting')
                    return coded,aus,probe
                coded,aus,probe=make(3,1)
                s=probe['streams'][0]
                require((s['profile'],s['width'],s['height'],s['pix_fmt'],s['has_b_frames'])==('Main' if profile=='main' else 'Main 10',w,h,fmt,0),'wrong source profile')
                traced=subprocess.run([str(gen),'-v','info','-i',str(path),'-c','copy','-bsf:v','trace_headers','-f','null','-'],capture_output=True,timeout=60,check=True).stderr.decode()
                active=[int(x)+1 for x in re.findall(r'num_ref_idx_l0_active_minus1[^\n]*= (\d+)',traced)]
                weights=re.findall(r'luma_weight_l0_flag\[\d+\][^\n]*= 1',traced)
                require(active and max(active)==3 and weights,'no actual 3-reference / weighted P syntax')
                ref=run([ff,'-v','error','-xerror','-threads','1','-f','hevc','-i',path,'-pix_fmt',fmt,'-f','rawvideo','-threads','1','pipe:'])
                got=run([fm,cmd,w,h,count],pack(aus))
                require(len(ref)==count*w*h*3//2*(1 if profile=='main' else 2) and got==ref,f'{profile} {w}x{h} reconstructed frame mismatch')
                if profile=='main10':require(any(v&3 for v, in struct.iter_unpack('<H',ref)),'no actual 10-bit precision')
                cases.append(dict(profile=profile,width=w,height=h,frames=count,max_active_refs=max(active),weighted_flags=len(weights),bitstream_sha=sha(coded),planes_sha=sha(ref)))
                for invalid in (aus[1:2],[aus[0],aus[1],aus[1]],[aus[0],aus[2]],[aus[0],aus[0]]):
                    run([fm,cmd,w,h,len(invalid)],pack(invalid),False);negative+=1
                run([fm,cmd,w,h,count],pack(aus)+b'!',False);negative+=1
                run([fm,'hevc-main10-multiref-decode' if profile=='main' else 'hevc-multiref-decode',w,h,count],pack(aus),False);negative+=1
                for other in (make(4,1)[1],make(3,1,2)[1]):
                    run([fm,cmd,w,h,count],pack(other),False);negative+=1
    print(json.dumps({'profile':'HEVC Main/Main10 consecutive weighted up-to-three-reference IDR/P, 420','binary_sha256':pins,'positive_cases':cases,'negative_cases':negative},indent=2))
if __name__=='__main__':main()
