#!/usr/bin/env python3
"""Check MPEG-2 ES access-unit framing, not decoding, against a pinned FFmpeg 9.1."""
import argparse
import hashlib
import json
import struct
import subprocess
import sys
import tempfile
from fractions import Fraction
from pathlib import Path


def require(cond, msg):
    if not cond:
        raise ValueError(msg)


def run(args, data=None):
    cmd = subprocess.run([str(x) for x in args], input=data, capture_output=True, timeout=60)
    require(cmd.returncode == 0, f'{args[0]} rc={cmd.returncode}: {cmd.stderr[:500]!r}')
    return cmd.stdout


def check(fm, ff, fp, path, width, height, fps, frames, gop, bf):
    run([ff, '-v', 'error', '-y', '-f', 'lavfi', '-i', f'testsrc2=size={width}x{height}:rate={fps}',
         '-frames:v', frames, '-c:v', 'mpeg2video', '-threads', 1, '-g', gop, '-bf', bf,
         '-f', 'mpeg2video', path])
    data = path.read_bytes()
    # Read packet positions/sizes from the reference demuxer/parser and actual
    # display-order frame types from its decoder, joined by source byte offset.
    pk = json.loads(run([fp, '-v', 'error', '-f', 'mpegvideo', '-show_packets', '-show_streams',
                         '-show_entries', 'packet=pos,size,flags,duration:stream=codec_name,width,height,time_base',
                         '-of', 'json', path]))
    fr = json.loads(run([fp, '-v', 'error', '-f', 'mpegvideo', '-show_frames', '-show_entries',
                         'frame=pkt_pos,pict_type,key_frame', '-of', 'json', path]))
    stream, = pk['streams']
    require((stream['codec_name'], stream['width'], stream['height']) == ('mpeg2video', width, height),
            'oracle stream shape mismatch')
    frame = {int(f['pkt_pos']): f for f in fr['frames']}
    packets = pk['packets']
    require(len(packets) == len(frame) == frames, 'oracle frame count mismatch')
    expect = bytearray()
    kinds = []
    pos = 0
    for p in packets:
        n = int(p['size'])
        require(int(p['pos']) == pos and n > 0 and pos + n <= len(data), 'oracle boundary gap')
        f = frame[pos]
        typ = {'I': 1, 'P': 2, 'B': 3}[f['pict_type']]
        kinds.append(typ)
        key = int(f['key_frame'])
        require(key == int('K' in p['flags']), 'reference key disagreement')
        period = int(p['duration']) * Fraction(stream['time_base'])
        require(period * Fraction(fps) == 1, 'oracle frame rate mismatch')
        orig = data[pos:pos+n]
        piccode = b'\x00\x00\x01\x00'
        require(orig.count(piccode) == 1, 'oracle packet contains multiple pictures')
        a = orig.index(piccode) + 4
        temporal = int.from_bytes(orig[a:a+2], 'big') >> 6
        expect.extend(struct.pack('>QIBBHHHII', pos, n, typ, key, temporal, width, height,
                                  period.numerator, period.denominator))
        expect.extend(orig)
        pos += n
    require(pos == len(data), 'oracle failed to cover entire ES')
    if bf:
        require(set(kinds) == {1, 2, 3}, 'missing I/P/B coverage')
    steps = [1, 3, 4, 17, 127, 4096]
    for step in steps:
        require(run([fm, 'mpeg2-parse', step], data) == expect, f'framing/metadata mismatch step={step}')
    return {'size': [width, height], 'rate': fps, 'gop': gop, 'b_frames': bf, 'frames': frames,
            'stream_sha256': hashlib.sha256(data).hexdigest(), 'bytes': len(data), 'chunks': steps,
            'byte_exact_packet_checks': frames * len(steps), 'result': 'PASS'}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('candidate', 'ffmpeg', 'ffprobe'):
        parser.add_argument('--' + name, type=Path, required=True)
        parser.add_argument('--' + name + '-sha', required=True)
    args = parser.parse_args()
    binaries = {k: getattr(args,k).resolve(strict=True) for k in ('candidate','ffmpeg','ffprobe')}
    pins = {k: hashlib.sha256(p.read_bytes()).hexdigest() for k,p in binaries.items()}
    for k in pins:
        require(pins[k] == getattr(args,k+'_sha'), k+' digest mismatch')
        if k != 'candidate':
            require(run([binaries[k],'-version']).decode().splitlines()[0].startswith(k+' version 9.1 '),
                    k+' not version 9.1')
    cases = []
    with tempfile.TemporaryDirectory(prefix='r03-mpeg-video08-') as tmp:
        for index, config in enumerate([(16,16,'24',1,1,0), (64,48,'25',10,4,0),
                            (128,96,'30000/1001',15,6,2), (80,50,'24000/1001',13,5,1)]):
            cases.append(check(binaries['candidate'], binaries['ffmpeg'], binaries['ffprobe'],
                               Path(tmp)/f'{index}.m2v', *config))
    print(json.dumps({'profile':'MPEG-2 ES progressive Main@Main packet framing only',
                      'passed':len(cases), 'binaries':pins,'cases':cases},indent=2))


if __name__ == '__main__':
    try: main()
    except (OSError,ValueError, KeyError,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}))
        sys.exit(1)
