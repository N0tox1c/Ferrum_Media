#!/usr/bin/env python3
"""Wave 08: packed v210/yuv4 native candidate vs pinned FFmpeg 9.1 in both directions."""
import argparse
import hashlib
import json
import struct
import subprocess
import sys
import tempfile
from pathlib import Path


def sha(b):
    return hashlib.sha256(b).hexdigest()


def need(cond, message):
    if not cond:
        raise ValueError(message)


def run(args, data=None):
    p = subprocess.run([str(x) for x in args], input=data, capture_output=True, timeout=30)
    need(p.returncode == 0, f'nonzero exit {p.returncode}: {p.stderr[:500]!r}')
    return p.stdout


def fixture(codec,w,h):
    if (w,h) == (1920,1080):
        # Non-power-of-two tile drifts across both planes and rows. Avoid
        # materializing millions of Python objects to generate one HD frame.
        if codec == 'v210':
            tile=b''.join(struct.pack('<H',4+(i*373+i//17+311)%1016) for i in range(4093))
            size=w*h*4
        else:
            tile=bytes((17+i*131+i//13)&255 for i in range(4093))
            size=w*h*3//2
        return (tile*(1+size//len(tile)))[:size]
    if codec == 'v210':
        values = [4,1019,5,1018,511,512,64,940,960,16]
        return b''.join(struct.pack('<H', values[i] if i<len(values) else 4+((i*373+i//17+311)%1016))
                        for i in range(w*h*2))
    return bytes((i*131+i//13+43)&255 for i in range(w*h*3//2))


def compare(fm,ff,fp,codec,fmt,w,h,directory):
    raw=fixture(codec,w,h)
    f=directory/'reference.mov'
    # Independent reference encoder and a trivial MOV carrier. Look up packet
    # position with ffprobe rather than trusting a hard-coded container header.
    run([ff,'-v','error','-y','-f','rawvideo','-video_size',f'{w}x{h}',
        '-pixel_format',fmt,'-i','pipe:0','-frames:v',1,'-c:v',codec,
        '-threads','1','-pix_fmt',fmt,'-f','mov',f],raw)
    info=json.loads(run([fp,'-v','error','-select_streams','v:0','-show_packets',
        '-show_streams','-show_entries','packet=pos,size:stream=codec_name,pix_fmt,width,height',
        '-of','json',f]))
    stream,=info['streams']; q,=info['packets']
    need((stream['codec_name'],stream['pix_fmt'],stream['width'],stream['height']) ==
         (codec,fmt,w,h),'reference shape or tag mismatch')
    pos,n=int(q['pos']),int(q['size']); enclosing=f.read_bytes()
    need(0<=pos<=len(enclosing)-n and n>0,'packet bounds invalid')
    ref_packet=enclosing[pos:pos+n]
    candidate_raw=run([fm,'video-decode',codec,fmt,w,h],ref_packet)
    need(candidate_raw==raw,'candidate decode of reference differs from input')
    candidate_packet=run([fm,'video-encode',codec,fmt,w,h],raw)
    need(len(candidate_packet)==n,'candidate packet length differs from reference')
    carrier=directory/'candidate.mov'
    carrier.write_bytes(enclosing[:pos]+candidate_packet+enclosing[pos+n:])
    decoded=run([ff,'-v','error','-threads','1','-i',carrier,'-frames:v',1,
                 '-pix_fmt',fmt,'-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'])
    need(decoded==raw,'reference decode of candidate differs from input')
    need(candidate_packet==ref_packet,'canonical coded packet differs')
    return {'codec':codec,'shape':[w,h],'decoded_bytes_each_direction':len(raw),
            'equal_coded_bytes':n,'raw_sha256':sha(raw),'packet_sha256':sha(ref_packet)}


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','ffprobe'):
        parser.add_argument('--'+name,type=Path,required=True)
        parser.add_argument('--'+name+'-sha',required=True)
    a=parser.parse_args()
    binaries={k:getattr(a,k).resolve(strict=True) for k in ('candidate','ffmpeg','ffprobe')}
    pins={k:sha(p.read_bytes()) for k,p in binaries.items()}
    for k,v in pins.items():
        need(v==getattr(a,k+'_sha'),k+' executable digest mismatch')
    for k in ('ffmpeg','ffprobe'):
        need(run([binaries[k],'-version']).decode().splitlines()[0].startswith(k+' version 9.1 '),k+' wrong version')
    cases=[]
    with tempfile.TemporaryDirectory(prefix='r03-packed08-') as tmp:
        for codec,fmt,shapes in [('v210','yuv422p10le',[(2,4),(4,5),(6,6),(46,7),(48,4),(50,9),(96,5),(1920,16),(1920,1080)]),
                                 ('yuv4','yuv420p',[(2,2),(4,2),(2,8),(18,10),(128,32),(1920,1080)])]:
            for w,h in shapes:
                try:
                    data=compare(binaries['candidate'],binaries['ffmpeg'],binaries['ffprobe'],
                                 codec,fmt,w,h,Path(tmp))
                except (ValueError,OSError,KeyError,subprocess.TimeoutExpired) as e:
                    raise ValueError(f'{codec} {w}x{h}: {e}') from e
                cases.append({'result':'PASS',**data})
    print(json.dumps({'profile':'v210/yuv4 bounded packed video','passed':len(cases),
                      'binaries':pins,'cases':cases},indent=2))


if __name__=='__main__':
    try: main()
    except (ValueError,OSError,KeyError,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}))
        sys.exit(1)
