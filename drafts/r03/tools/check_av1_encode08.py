#!/usr/bin/env python3
"""Verify the bounded rav1e still-picture profile against FFmpeg 9.1 + libdav1d."""
import argparse
import hashlib
import json
import math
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


def inspect_obus(data):
    off=0
    units=[]
    while off<len(data):
        header=data[off]
        off+=1
        require(not (header & 0x85) and header & 2, 'not a size-delimited, unextended OBU')
        tag=(header>>3)&15
        length=0
        for i in range(8):
            require(off < len(data), 'truncated OBU length')
            b=data[off]
            off+=1
            length |= (b&127) << (7*i)
            if b<128:
                break
        else:
            raise ValueError('bad OBU length')
        require(off+length<=len(data),'truncated OBU payload')
        if tag==1:
            require(length and data[off] >> 3 == 3, 'expected Main profile + reduced still-picture header')
        off+=length
        units.append(tag)
    require(units.count(1)==1 and (units.count(6)==1 or (units.count(3)==1 and 4 in units)), 'no unique sequence/header and picture')
    return units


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
    with tempfile.TemporaryDirectory(prefix='ferrum-av1-') as td:
        path=Path(td)/'picture.obu'
        for w,h,phase in ((16,16,0),(34,18,17),(160,96,39),(640,480,63)):
            raw=sample(w,h,phase)
            output=run([fm,'video-encode','av1','yuv420p',w,h],raw)
            units=inspect_obus(output)
            path.write_bytes(output)
            streams=json.loads(run([fp,'-v','error','-f','obu','-count_packets','-show_streams','-of','json',path]))['streams']
            require(len(streams)==1,'wrong stream count')
            s=streams[0]
            require((s.get('codec_name'),s.get('profile'),s.get('width'),s.get('height'),s.get('pix_fmt'),s.get('color_range'),s.get('nb_read_packets'))
                    ==('av1','Main',w,h,'yuv420p','tv','1'),'reference stream parameters mismatch')
            decoded=run([ff,'-nostdin','-v','error','-xerror','-f','obu','-c:v','libdav1d','-threads','1','-i',path,
                         '-map','0:v:0','-c:v','rawvideo','-threads','1','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'])
            require(len(raw)==len(decoded),'wrong decoded byte count')
            sizes=(w*h,w*h//4,w*h//4)
            off=0
            metrics=[]
            for n in sizes:
                diffs=[x-y for x,y in zip(raw[off:off+n],decoded[off:off+n])]
                peak=max(map(abs,diffs))
                rms=math.sqrt(sum(d*d for d in diffs)/n)
                require(peak<=40 and rms<=8.0,f'coded picture distortion outside fixture bound (peak={peak}, rms={rms})')
                metrics.append({'samples':n,'peak':peak,'rms':rms})
                off+=n
            cases.append({'name':f'av1-still:{w}x{h}','result':'PASS','sample_bytes':len(raw),'coded_bytes':len(output),
                          'sequence_obu_types':units,'planes':metrics,'source_sha256':sha(raw),'av1_sha256':sha(output),
                          'decoded_sha256':sha(decoded)})
        for tag,w,h,fmt,bytes_in in [('odd-truncated-chroma',17,16,'yuv420p',bytes(17*16+2*9*8-1)),
                                    ('over-limit',642,16,'yuv420p',bytes(642*16*3//2)),
                                    ('unsupported-chroma-422',16,16,'yuv422p',bytes(16*16*2)),
                                    ('extent',16,16,'yuv420p',bytes(16*16*3//2-1))]:
            run([fm,'video-encode','av1',fmt,w,h],bytes_in,success=False)
            cases.append({'name':'av1-reject:'+tag,'result':'PASS','scope':'CLI profile self-regression'})
    print(json.dumps({'scope':'AV1 bounded still-picture encode only, no decoder/sequence/codec-wide parity',
                      'reference_decoder':'libdav1d','sha256':pins,'cases':cases,'passed':len(cases)},indent=2))
    return 0


if __name__=='__main__':
    try:
        sys.exit(main())
    except (ValueError,OSError,KeyError,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}))
        sys.exit(1)
