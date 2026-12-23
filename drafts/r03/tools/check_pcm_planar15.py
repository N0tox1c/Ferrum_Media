#!/usr/bin/env python3
"""Compare packet-local planar PCM transposition with a pinned FFmpeg 9.1 NUT oracle."""
import argparse
import json
from pathlib import Path
from check_pcm_wire13 import digest, run

CODECS = {
    'pcm_s8_planar': ('u8', 1),
    'pcm_s16le_planar': ('s16le', 2),
    'pcm_s16be_planar': ('s16le', 2),
    'pcm_s24le_planar': ('s24le', 3),
    'pcm_s32le_planar': ('s32le', 4),
}

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for tool in ('candidate', 'ffmpeg', 'ffprobe'):
        parser.add_argument('--'+tool, required=True, type=Path)
        parser.add_argument('--'+tool+'-sha', required=True)
    args = parser.parse_args()
    fm, ff, probe = [getattr(args, name).resolve() for name in ('candidate', 'ffmpeg', 'ffprobe')]
    for path, name in [(fm, 'candidate'), (ff, 'ffmpeg'), (probe, 'ffprobe')]:
        if digest(path.read_bytes()) != getattr(args, name+'_sha'):
            raise ValueError(f'{name} hash mismatch')
    for exe, name in [(ff, 'ffmpeg'), (probe, 'ffprobe')]:
        if not run([exe, '-version']).startswith(f'{name} version 9.1 '.encode()):
            raise ValueError(f'wrong {name} oracle')
    cases = []
    for codec, (canonical, n) in CODECS.items():
        mask=(1<<(8*n))-1
        for channels in (1, 2):
            # Two independent packet extents; odd frame count and distinct lanes
            # make incorrect whole-file transposition and endian handling visible.
            for frames, rate in ((1, 8000), (257, 48000)):
                raw = bytearray()
                for i in range(frames):
                    for ch in range(channels):
                        edges=[0, mask, mask//2, mask//2+1]
                        v = (edges[(i+ch)%4] if i<4 and n>1 else (i*139+ch*173 if n==1 else (i*0x85ebca6b ^ (1+ch)*0xc2b2ae35 ^ i*i)))
                        raw.extend((v&mask).to_bytes(n,'little'))
                raw = bytes(raw)
                nut = run([ff,'-v','error','-f',canonical,'-ar',rate,'-ac',channels,'-i','pipe:0',
                           '-c:a',codec,'-f','nut','pipe:1'],raw)
                meta=json.loads(run([probe,'-v','error','-f','nut','-show_entries',
                                    'stream=codec_name,channels:packet=pos,size','-of','json','pipe:0'],nut))
                packet, = meta['packets']
                stream, = meta['streams']
                if stream['codec_name']!=codec or stream['channels']!=channels:
                    raise ValueError('wrong NUT stream descriptor')
                start, size = int(packet['pos']), int(packet['size'])
                if size!=len(raw) or start<0 or start+size>len(nut):
                    raise ValueError('unexpected packet extent')
                ref=nut[start:start+size]
                coded=run([fm,'encode',codec,rate,channels],raw)
                decoded=run([fm,'decode',codec,rate,channels],ref)
                if coded!=ref or decoded!=raw: raise ValueError(f'{codec} native/reference mismatch')
                rebuilt=nut[:start]+coded+nut[start+size:]  # preserve system-independent NUT envelope
                cross=run([ff,'-v','error','-f','nut','-i','pipe:0','-c:a','pcm_'+canonical,'-f',canonical,'pipe:1'],rebuilt)
                if cross!=raw: raise ValueError(f'{codec} reference decode mismatch')
                cases.append(dict(codec=codec,channels=channels,frames=frames,rate=rate,bytes=size,wire_sha=digest(coded),raw_sha=digest(raw)))
    print(json.dumps(dict(profile='packet-local planar wire PCM with interleaved typed frames; mono/stereo',candidate=args.candidate_sha,
                          ffmpeg=args.ffmpeg_sha, ffprobe=args.ffprobe_sha,cases=cases),indent=2))
if __name__=='__main__': main()
