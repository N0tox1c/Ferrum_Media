#!/usr/bin/env python3
"""Independent MPEG-2 single-I table-one differential, including every AC table-one prefix/sign."""
import argparse
import hashlib
import json
import random
import subprocess
from pathlib import Path


def sha(data):
    return hashlib.sha256(data).hexdigest()


def call(args, data=b''):
    return subprocess.run([str(x) for x in args], input=data, capture_output=True, timeout=60)


def read(args, data=b''):
    r = call(args, data)
    if r.returncode:
        raise ValueError(f"{args[1]} exited {r.returncode}: {r.stderr[:500]!r}")
    return r.stdout


def source(generator, codec, width, height, q, raw):
    return read([generator, '-v', 'error', '-f', 'rawvideo', '-pix_fmt', 'yuv420p',
                 '-s', f'{width}x{height}', '-r', '25', '-i', 'pipe:0', '-frames:v', '1',
                 '-q:v', q, '-intra_vlc', '1', '-slices', height // 16, '-threads', '1', '-c:v', codec,
                 '-f', codec, 'pipe:1'], raw)


def table_picture(header, reject=False):
    # Enumerate *wire prefixes only*, not the implementation's run/level values.
    # The independent reference must reconstruct the same coefficients/samples.
    ranges = [(2, 2, 2), (3, 2, 2), (3, 6, 6), (4, 7, 7),
              (5, 5, 7), (5, 28, 29), (6, 4, 7), (7, 4, 7), (7, 120, 124),
              (8, 32, 39), (8, 250, 253), (8, 254, 255), (9, 4, 5), (9, 7, 7),
              (10, 12, 13), (12, 17, 18), (12, 21, 31), (13, 16, 22),
              (13, 27, 31)] + [(n, 16, 31) for n in range(14, 17)]
    # 12-bit code space has gaps 24, 27 and 29 (table-one assigns those
    # run/levels shorter words). Remove those.
    words = [format(v, f'0{n}b') + sign for n, lo, hi in ranges
             for v in range(lo, hi + 1) if not (n == 12 and v in (24, 27, 29)) for sign in '01']
    assert len(words) == 222
    blocks = 0
    data = bytearray(header)
    for row in range(3):
        data += bytes((0, 0, 1, row + 1))
        bits = '010110'  # slice quantiser_scale_code 11, no extra_information
        for _col in range(16):
            bits += '11'  # address_increment=1; intra macroblock
            for k in range(6):
                bits += '100' if k < 4 else '00'  # DC size zero
                if blocks < len(words):
                    bits += '0' * 16 if reject and blocks == 0 else words[blocks]
                bits += '0110'  # end_of_block
                blocks += 1
        bits += '0' * (-len(bits) % 8)
        data += int(bits, 2).to_bytes(len(bits) // 8, 'big')
    return bytes(data) + bytes.fromhex('000001b7')


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('ffmpeg', 'fixture-generator', 'candidate'):
        parser.add_argument('--' + name, type=Path, required=True)
        parser.add_argument('--' + name + '-sha', required=True)
    a = parser.parse_args()
    f, g, c = (p.resolve() for p in (a.ffmpeg, a.fixture_generator, a.candidate))
    for p, expected in ((f, a.ffmpeg_sha), (g, a.fixture_generator_sha), (c, a.candidate_sha)):
        if sha(p.read_bytes()) != expected:
            raise ValueError('binary hash mismatch: ' + p.name)
    if not read([f, '-version']).startswith(b'ffmpeg version 9.1 '):
        raise ValueError('not the FFmpeg 9.1 test oracle')
    cases = []
    rejected = []
    for codec in ('mpeg2video',):
        for label, w, h, q in [('all-111-vlcs-both-signs', 256, 48, 5),
                               ('noise-q2', 64, 32, 2), ('noise-q7', 128, 48, 7),
                               ('texture-q4', 96, 80, 4)]:
            rng = random.Random(1517)
            if label == 'texture-q4':
                raw = bytes(((x * 7) ^ (y * 13 + (x // 5) * 29)) % 256
                            for ww, hh in [(w, h), (w//2, h//2), (w//2, h//2)]
                            for y in range(hh) for x in range(ww))
            elif label.startswith('all-'):
                raw = bytes([128]) * (w * h * 3 // 2)
            else:
                raw = bytes(rng.randrange(256) for _ in range(w * h * 3 // 2))
            coded = source(g, codec, w, h, q, raw)
            args = [c, 'video-decode', codec, 'yuv420p', w, h]
            if label.startswith('all-'):
                hdata = coded[:coded.index(bytes.fromhex('00000101'))]
                coded = table_picture(hdata)
                failed = call(args, table_picture(hdata, reject=True))
                if not failed.returncode or failed.stdout:
                    raise ValueError('invalid zero prefix accepted')
                rejected.append(codec + ':invalid-zero-prefix')
            reference = read([f, '-v', 'error', '-xerror', '-err_detect', 'explode', '-f',
                              'mpegvideo', '-i', 'pipe:0', '-threads', '1', '-c:v', 'rawvideo',
                              '-pix_fmt', 'yuv420p', '-f', 'rawvideo', 'pipe:1'], coded)
            try: output = read(args, coded)
            except ValueError as exc: raise ValueError(label) from exc
            if len(output) != len(reference) or len(output) != w*h*3//2:
                raise ValueError('decoded picture extent')
            peak = max(abs(x-y) for x,y in zip(output, reference))
            if peak > 2:
                raise ValueError((codec, label, peak))
            cases.append(dict(codec=codec, case=label, width=w, height=h, samples=len(output),
                              max_abs_error=peak, coded_sha256=sha(coded),
                              candidate_raw_sha256=sha(output), reference_raw_sha256=sha(reference)))
    print(json.dumps(dict(result='PASS', passed=len(cases), cases=cases, rejected=rejected,
                          ffmpeg_sha256=a.ffmpeg_sha, fixture_generator_sha256=a.fixture_generator_sha,
                          candidate_sha256=a.candidate_sha), indent=2))


if __name__ == '__main__':
    main()
