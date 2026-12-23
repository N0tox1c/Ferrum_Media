#!/usr/bin/env python3
"""Qualification only: bidirectional QuickTime Animation full-intra RGB/ARGB samples.

A one-sample MOV from the pinned FFmpeg is the fixture. The test substitutes
the *candidate's actual packet*, changing only mdat size and stsz. Probe must
then independently locate exactly that packet. This is not a Ferrum MOV muxer.
"""
import argparse
import hashlib
import json
from pathlib import Path
import struct
import subprocess
import sys
import tempfile


def need(ok, msg):
    if not ok:
        raise ValueError(msg)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def run(args, data=None):
    p = subprocess.run(list(map(str, args)), input=data, capture_output=True, timeout=30)
    need(p.returncode == 0, f'{args[1]} exited {p.returncode}: {p.stderr[:320]!r}')
    return p.stdout


def atoms(b, start, end):
    while start < end:
        need(end - start >= 8, 'truncated MOV atom')
        size, typ = struct.unpack_from('>I4s', b, start)
        need(8 <= size <= end - start, 'invalid/extended MOV atom')
        yield typ, start, size
        start += size


def get_atom(b, start, end, path):
    key, *tail = path
    matches = [(p, n) for typ, p, n in atoms(b, start, end) if typ == key]
    need(len(matches) == 1, 'expected one '+repr(key))
    p, n = matches[0]
    return get_atom(b, p+8, p+n, tail) if tail else (p, n)


def replace_sample(container, old_packet, new_packet):
    b = bytearray(container)
    leaf = [b'moov', b'trak', b'mdia', b'minf', b'stbl']
    m, ml = get_atom(b, 0, len(b), [b'mdat'])
    t, tl = get_atom(b, 0, len(b), leaf+[b'stsz'])
    c, cl = get_atom(b, 0, len(b), leaf+[b'stco'])
    need(tl == 20 and cl == 20 and m < t and m < c, 'expected one-sample MOV, trailing moov')
    need(struct.unpack_from('>III', b, t+8) == (0, len(old_packet), 1), 'stsz mismatch')
    need(struct.unpack_from('>III', b, c+8) == (0, 1, m+8), 'stco mismatch')
    need(bytes(b[m+8:m+ml]) == old_packet, 'original mdat differs from probed sample')
    struct.pack_into('>I', b, t+12, len(new_packet))
    struct.pack_into('>I', b, m, len(new_packet)+8)
    b[m+8:m+ml] = new_packet
    return bytes(b)


def probe_sample(fp, path, w, h, wire_format):
    j = json.loads(run([fp, '-v', 'error', '-select_streams', 'v:0', '-show_packets',
                        '-show_streams', '-of', 'json', path]))
    s, = j['streams']
    p, = j['packets']
    need((s['codec_name'], s['codec_tag_string'], s['pix_fmt'], s['width'], s['height'])
         == ('qtrle', 'rle ', wire_format, w, h), 'MOV sample description mismatch')
    need('K' in p['flags'], 'reference packet not a keyframe')
    data = path.read_bytes()
    start, size = int(p['pos']), int(p['size'])
    need(0 <= start and size >= 7 and start + size <= len(data), 'sample extent')
    return data[start:start+size]


def pixels(w, h, channels, pattern):
    acc = bytearray()
    for y in range(h):
        for x in range(w):
            if pattern == 'runs':
                x0 = (x // 128) + 71*y
            elif pattern == 'literals':
                x0 = x + 23*y
            else:
                x0 = x if y % 2 == 0 else x // 3
            # Hidden RGB under transparent pixels is deliberately nonzero.
            acc.extend(((13*x0+7*y+19*k+31*k*x0+29) & 255)
                       if k != 3 else (0 if x0 % 3 == 0 else (255-x0*7) & 255)
                       for k in range(channels))
    return bytes(acc)


def qualify(fm, ff, fp):
    base = ['-v', 'error', '-nostdin']
    cases = []
    with tempfile.TemporaryDirectory(prefix='ferrum-qtrle-') as td:
        path = Path(td)/'sample.mov'
        cand = Path(td)/'candidate.mov'
        for pix, wire, c in [('rgb24', 'rgb24', 3), ('rgba', 'argb', 4)]:
            for w,h,pattern in [(1,1,'mixed'),(9,5,'mixed'),(257,3,'runs'),(259,2,'literals')]:
                raw = pixels(w, h, c, pattern)
                run([ff,*base,'-y','-f','rawvideo','-pix_fmt',pix,'-s',f'{w}x{h}',
                     '-i','pipe:0','-frames:v','1','-c:v','qtrle','-threads','1',
                     '-pix_fmt',wire,'-map_metadata','-1','-fflags','+bitexact',path], raw)
                ref = probe_sample(fp, path, w, h, wire)
                output = run([fm,'video-decode','qtrle',pix,w,h], ref)
                need(output == raw, 'reference packet decoded incorrectly')
                enc = run([fm,'video-encode','qtrle',pix,w,h], raw)
                cand.write_bytes(replace_sample(path.read_bytes(), ref, enc))
                need(probe_sample(fp, cand, w, h, wire) == enc, 'candidate packet framing')
                decoded = run([ff,*base,'-err_detect','explode','-i',cand,'-frames:v','1',
                               '-pix_fmt',pix,'-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'])
                need(decoded == raw, 'candidate packet decoded incorrectly by reference')
                cases.append(dict(name=f'qtrle:{pix}:{w}x{h}:{pattern}', result='PASS',
                                  pixels=w*h, pixel_bytes=len(raw), pixels_sha256=sha(raw),
                                  native_bytes=len(enc), reference_bytes=len(ref),
                                  native_packet_sha256=sha(enc), reference_packet_sha256=sha(ref)))
    return cases


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','ffprobe'):
        parser.add_argument('--'+name, type=Path, required=True)
        parser.add_argument('--'+name+'-sha', required=True)
    a = parser.parse_args()
    bins = {n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
    hashes = {n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,h in hashes.items(): need(h == getattr(a,n+'_sha'), 'binary hash mismatch: '+n)
    for n in ('ffmpeg','ffprobe'):
        need(run([bins[n],'-version']).decode().splitlines()[0].startswith(n+' version 9.1 '),
             'unexpected reference version')
    cases = qualify(bins['candidate'],bins['ffmpeg'],bins['ffprobe'])
    print(json.dumps(dict(profile='qtrle-full-intra-rgb24-argb32', result='PASS',
                          binaries=hashes, passed=len(cases), cases=cases), indent=2))
    return 0


if __name__ == '__main__':
    try: sys.exit(main())
    except (ValueError, KeyError, OSError, struct.error, subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}))
        sys.exit(1)
