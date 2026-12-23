#!/usr/bin/env python3
"""Compare persistent AV1 Main I/P reconstruction against pinned 9.1 libdav1d."""
import argparse, json, os, struct, subprocess, sys
from pathlib import Path
from check_av1_sequence09 import frame, need, run, sha


def units(data):
    offset = 0
    start = None
    result = []
    while offset < len(data):
        at = offset
        header = data[offset]
        offset += 1
        need(header & 0x87 == 2, 'sized base-layer OBU')
        length = 0
        for n in range(4):
            value = data[offset]
            offset += 1
            length |= (value & 127) << (7*n)
            if value < 128:
                break
        else:
            raise ValueError('bad OBU size')
        offset += length
        need(offset <= len(data), 'OBU extent')
        if (header >> 3) & 15 == 2:
            if start is not None:
                result.append(data[start:at])
            start = at
    need(start is not None, 'missing AU delimiter')
    return result + [data[start:]]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for key in ('candidate','ffmpeg','ffprobe','fixture-generator'):
        parser.add_argument('--'+key,type=Path,required=True)
        parser.add_argument('--'+key+'-sha',required=True)
    a = parser.parse_args()
    bins = {key:getattr(a,key).resolve(strict=True) for key in ('candidate','ffmpeg','ffprobe','fixture_generator')}
    pins = {k:sha(v.read_bytes()) for k,v in bins.items()}
    for k,v in pins.items():
        need(v == getattr(a,k+'_sha'), 'wrong binary digest '+k)
        if k in ('ffmpeg','ffprobe'):
            need(run([bins[k],'-version']).startswith((k+' version 9.1 ').encode()),'wrong reference version')
    fm, ff, fp, gen = (bins[k] for k in ('candidate','ffmpeg','ffprobe','fixture_generator'))
    cases = []
    for origin in ('libaom','Ferrum-rav1e'):
        for w,h,n in ((16,16,2),(34,18,6),(96,64,12),(320,240,4)):
            raw = b''.join(frame(w,h,i) for i in range(n))
            if origin == 'libaom':
                obu = run([gen,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}',
                       '-r','25','-i','pipe:0','-frames:v',n,'-c:v','libaom-av1','-cpu-used','8',
                       '-threads','1','-lag-in-frames','0','-g','8','-crf','30','-f','obu','pipe:1'],raw)
            else:
                obu = run([fm,'av1-sequence-encode',w,h,n],raw)
            aus = units(obu)
            need(len(aus)==n,'wrong number of packets')
            typ = json.loads(run([fp,'-v','error','-f','obu','-show_frames','-show_entries',
                      'frame=pict_type,key_frame','-of','json','pipe:0'],obu))['frames']
            need(len(typ)==n and typ[0]['key_frame']==1 and any(x['pict_type']=='P' for x in typ),'I/P qualification')
            ref = run([ff,'-v','error','-f','obu','-c:v','libdav1d','-i','pipe:0','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],obu)
            framed = b''.join(struct.pack('>I',len(au))+au for au in aus)
            got = run([fm,'av1-sequence-decode',w,h,n],framed)
            need(len(ref)==w*h*3*n//2 and ref==got,f'pixel mismatch {origin}/{w}x{h}x{n}')
            cases.append({'origin':origin,'shape':[w,h],'frames':n,'types':[x['pict_type'] for x in typ],
                'obu_sha256':sha(obu),'decoded_sha256':sha(got),'bytes':len(got)})
    print(json.dumps({'profile':'AV1 Main bounded I/P','passed':len(cases),'binaries':pins,'cases':cases},indent=2))


if __name__ == '__main__':
    try:
        main()
    except (ValueError, OSError, subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}))
        sys.exit(1)
