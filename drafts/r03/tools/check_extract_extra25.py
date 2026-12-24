#!/usr/bin/env python3
"""Compare native AVC/HEVC extract_extradata against packet and side-data hashes."""
import argparse,json,struct,tempfile
from pathlib import Path
from check_h264_sequence11 import require,sha,run,sample

def main():
    p=argparse.ArgumentParser(description=__doc__)
    names=('candidate','ffmpeg','ffprobe','producer')
    for n in names:
        p.add_argument('--'+n,type=Path,required=True)
        p.add_argument('--'+n+'-sha',required=True)
    a=p.parse_args()
    bins={n:getattr(a,n).resolve(strict=True) for n in names}
    pins={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n in names:require(pins[n]==getattr(a,n+'_sha'),'binary SHA mismatch: '+n)
    for n in ('ffmpeg','ffprobe'):require(run([bins[n],'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference')
    fm,ff,fp,gen=bins.values()
    cases=[]; negative=0
    with tempfile.TemporaryDirectory() as td:
        for codec in ('h264','hevc'):
            for aud in (0,1):
                w,h,count=96,64,7
                raw=b''.join(sample(w,h,i) for i in range(count))
                common=f'keyint=3:min-keyint=3:scenecut=0:bframes=0:repeat-headers=1:aud={aud}'
                settings=['-c:v','libx264','-x264-params',common] if codec=='h264' else ['-c:v','libx265','-x265-params',common+':pools=none:frame-threads=1:log-level=error']
                coded=run([gen,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:','-threads','1',*settings,'-f',codec,'pipe:'],raw)
                path=Path(td)/('sample.'+codec);path.write_bytes(coded)
                packets=json.loads(run([fp,'-v','error','-f',codec,'-show_packets','-of','json',path]))['packets']
                aus=[coded[int(x['pos']):int(x['pos'])+int(x['size'])] for x in packets]
                require(len(aus)==count and b''.join(aus)==coded,'incomplete packet fixture')
                for remove in (0,1):
                    mode='remove' if remove else 'keep'
                    oracle=run([ff,'-v','error','-f',codec,'-i',path,'-map','0:v','-c','copy','-bsf:v',f'extract_extradata=remove={remove}','-f','framehash','-']).decode()
                    rows=[line.split(',') for line in oracle.splitlines() if not line.startswith('#')]
                    require(len(rows)==count,'wrong framehash packet count')
                    side_count=0; payload_bytes=0; config_bytes=0
                    for i,(au,row) in enumerate(zip(aus,rows)):
                        result=run([fm,'extract-extradata',codec,mode],au)
                        require(len(result)>=4,'missing result record')
                        n=struct.unpack('>I',result[:4])[0]
                        extra=result[4:4+n];payload=result[4+n:]
                        require(len(extra)==n and len(payload)==int(row[4]) and sha(payload)==row[5].strip(),'payload mismatch')
                        if len(row)>6:
                            require(len(row)==9 and row[6].strip()=='S=1','oracle side data ambiguity')
                            require(n==int(row[7]) and sha(extra)==row[8].strip(),'configuration side data mismatch')
                            side_count+=1
                        else:require(n==0,'unexpected extracted configuration')
                        if not remove:require(payload==au,'keep mode changed bytes')
                        if n==0:require(payload==au,'no-configuration packet changed bytes')
                        payload_bytes+=len(payload); config_bytes+=n
                    require(0<side_count<count,'need both configuration and ordinary P packets')
                    cases.append(dict(codec=codec,aud=aud,mode=mode,packets=count,configuration_packets=side_count,payload_bytes=payload_bytes,configuration_bytes=config_bytes,bitstream_sha=sha(coded),framehash_sha=sha(oracle.encode())))
                # Deliberately malformed fixtures use only native reject paths.
                for malformed in [b'\x11'+aus[0],aus[0]+aus[1],b'\0\0\1',b'\0\0\1\xff\x80']:
                    run([fm,'extract-extradata',codec,'remove'],malformed,False)
                    negative+=1
    print(json.dumps(dict(profile='avc-hevc-single-slice-annexb-extract-extradata',binary_sha256=pins,positive_cases=cases,negative_cases=negative),indent=2))
if __name__=='__main__':main()
