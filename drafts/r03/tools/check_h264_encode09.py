#!/usr/bin/env python3
"""Verify the bounded rusty_h264 independent IDR profile against FFmpeg 9.1."""
import argparse
import hashlib
import json
import math
import random
import subprocess
import sys
import tempfile
from pathlib import Path


def require(ok, message):
    if not ok:
        raise ValueError(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def run(argv, data=None, success=True):
    p = subprocess.run(list(map(str, argv)), input=data, capture_output=True, timeout=180)
    if success:
        require(p.returncode == 0, f'exit {p.returncode}: {p.stderr[:500]!r}')
    else:
        require(p.returncode != 0 and not p.stdout, 'unexpected success/nonempty output')
    return p.stdout


def sample(w, h, phase):
    # Three distinct 8-bit studio-range planes; asymmetric ramps reveal stride,
    # component-order and subsampling mistakes that a monochrome test would miss.
    return b''.join(bytes(lo + ((x*dx + y*dy + phase*(plane+1)) % span)
                          for y in range(ph) for x in range(pw))
                    for plane, (pw, ph, lo, span, dx, dy) in enumerate((
                        (w,h,16,220,3,7),(w//2,h//2,16,225,11,2),
                        (w//2,h//2,16,225,1,13))))


def inspect_nals(data):
    import re
    starts = list(re.finditer(rb'\x00{2,3}\x01', data))
    require(starts and starts[0].start()==0, 'not Annex B')
    types = []
    for i, start in enumerate(starts):
        end=starts[i+1].start() if i+1<len(starts) else len(data)
        nal=data[start.end():end]
        require(nal and not nal[0]&128,'invalid NAL')
        types.append(nal[0]&31)
        if types[-1]==7:
            require(len(nal)>3 and nal[1]==66 and nal[2]&0x40, 'not Constrained Baseline SPS')
    require(types.count(7)==1 and types.count(8)==1 and types.count(5)==1
            and all(n in (5,6,7,8,9,10,11,12) for n in types), 'not one independent IDR AU')
    require(types.index(7)<types.index(8)<types.index(5),'SPS/PPS/IDR order')
    return types


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        parser.add_argument('--'+n,type=Path,required=True)
        parser.add_argument('--'+n+'-sha',required=True)
    a=parser.parse_args()
    bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
    pins={n:sha(path.read_bytes()) for n,path in bins.items()}
    for n,v in pins.items():
        require(v==getattr(a,n+'_sha'),'unexpected binary SHA '+n)
    for n in ('ffmpeg','ffprobe'):
        require(run([bins[n],'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference version')
    fm,ff,fp=(bins[n] for n in ('candidate','ffmpeg','ffprobe'))
    cases=[]
    with tempfile.TemporaryDirectory(prefix='ferrum-h264-') as td:
        path=Path(td)/'picture.h264'
        cases_in=[(f'{w}x{h}',w,h,sample(w,h,phase))
                  for w,h,phase in ((16,16,0),(34,18,17),(160,96,39),(640,480,63))]
        rng=random.Random(44)
        cases_in.append(('noise-64x64',64,64,bytes(rng.randrange(256) for _ in range(64*64*3//2))))
        def decode(path):
            return run([ff,'-nostdin','-v','error','-xerror','-f','h264','-c:v','h264','-threads','1','-i',path,
                        '-map','0:v:0','-c:v','rawvideo','-threads','1','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'])
        for name,w,h,raw in cases_in:
            output=run([fm,'video-encode','h264','yuv420p',w,h],raw)
            units=inspect_nals(output)
            path.write_bytes(output)
            streams=json.loads(run([fp,'-v','error','-f','h264','-count_packets','-show_streams','-of','json',path]))['streams']
            require(len(streams)==1,'wrong stream count')
            s=streams[0]
            require((s.get('codec_name'),s.get('profile'),s.get('width'),s.get('height'),s.get('pix_fmt'),s.get('nb_read_packets'))
                    ==('h264','Constrained Baseline',w,h,'yuv420p' ,'1'),'reference stream parameters mismatch')
            require(s.get('color_range','unknown')=='unknown', 'unexpected signalled video range')
            require(all(s.get(k,'unknown')=='unknown' for k in ('color_space','color_transfer','color_primaries')), 'unexpected signalled color metadata')
            decoded=decode(path)
            require(len(raw)==len(decoded),'wrong decoded byte count')
            sizes=(w*h,w*h//4,w*h//4)
            off=0
            metrics=[]
            for n in sizes:
                diffs=[x-y for x,y in zip(raw[off:off+n],decoded[off:off+n])]
                peak=max(map(abs,diffs))
                rms=math.sqrt(sum(d*d for d in diffs)/n)
                require(peak<=20 and rms<=5.0,f'coded picture distortion outside fixture bound (peak={peak}, rms={rms})')
                metrics.append({'samples':n,'peak':peak,'rms':rms})
                off+=n
            cases.append({'name':f'h264-idr:{name}','result':'PASS','sample_bytes':len(raw),'coded_bytes':len(output),
                          'nal_types':units,'planes':metrics,'source_sha256':sha(raw),'h264_sha256':sha(output),
                          'decoded_sha256':sha(decoded)})
        # Exact byte-level reconstruction must agree for a shared aligned
        # encode/decode profile; this is not a lossy source↔output equality test.
        raw=sample(64,64,23)
        au=run([fm,'video-encode','h264','yuv420p',64,64],raw)
        path.write_bytes(au)
        expected=decode(path)
        got=run([fm,'video-decode','h264','yuv420p',64,64],au)
        require(len(expected)==len(raw) and got==expected,'own encoded AU reconstruction differs from FFmpeg')
        cases.append({'name':'h264-idr:own-decode','result':'PASS','coded_bytes':len(au),
                      'sample_bytes':len(got),'h264_sha256':sha(au),'decoded_sha256':sha(got)})
        # Independently coded pictures must remain distinct when their
        # Annex-B AUs are concatenated; this does not assert inter prediction
        # or fixed-rate timing. Compare all bytes against individual decodes.
        aus=[]
        pictures=[]
        for phase in (1,77,133):
            au=run([fm,'video-encode','h264','yuv420p',160,96],sample(160,96,phase))
            inspect_nals(au)
            aus.append(au)
            path.write_bytes(au)
            pictures.append(decode(path))
        require(all(len(p)==160*96*3//2 for p in pictures) and len({sha(p) for p in pictures})==3,
                'standalone AU decoded count or distinction mismatch')
        stream=b''.join(aus)
        path.write_bytes(stream)
        concatenated=decode(path)
        require(concatenated==b''.join(pictures),'concatenated independent AUs differ from single decodes')
        cases.append({'name':'h264-idr:concat-three','result':'PASS','coded_bytes':len(stream),
                      'sample_bytes':len(concatenated),'h264_sha256':sha(stream),'decoded_sha256':sha(concatenated)})
        for tag,w,h,fmt,bytes_in in [('odd',17,16,'yuv420p',bytes(17*16+2*9*8)),
                                    ('over-limit',642,16,'yuv420p',bytes(642*16*3//2)),
                                    ('chroma',16,16,'yuv444p',bytes(16*16*3)),
                                    ('extent',16,16,'yuv420p',bytes(16*16*3//2-1))]:
            run([fm,'video-encode','h264',fmt,w,h],bytes_in,success=False)
            cases.append({'name':'h264-reject:'+tag,'result':'PASS','scope':'CLI profile self-regression'})
    print(json.dumps({'scope':'H.264 bounded independent IDR encode only, no decoder/inter-frame/codec-wide parity',
                      'reference_decoder':'h264','sha256':pins,'cases':cases,'passed':len(cases)},indent=2))
    return 0


if __name__=='__main__':
    try:
        sys.exit(main())
    except (ValueError,OSError,KeyError,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}))
        sys.exit(1)
