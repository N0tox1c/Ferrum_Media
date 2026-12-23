#!/usr/bin/env python3
"""Exhaustive VIDC octet decode against pinned FFmpeg 9.1; no encoder claim."""
import argparse,json
from pathlib import Path
from check_pcm_wire13 import digest,run

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg'):
        p.add_argument('--'+name,required=True,type=Path)
        p.add_argument('--'+name+'-sha',required=True)
    a=p.parse_args()
    fm,ff=a.candidate.resolve(),a.ffmpeg.resolve()
    for path,pin in [(fm,a.candidate_sha),(ff,a.ffmpeg_sha)]:
        if digest(path.read_bytes())!=pin: raise ValueError(f'{path} hash mismatch')
    if not run([ff,'-version']).startswith(b'ffmpeg version 9.1 '): raise ValueError('wrong oracle')
    cases=[]
    for ch in [1,2]:
        source=bytes(range(256))
        ref=run([ff,'-v','error','-f','vidc','-ar',48000,'-ac',ch,'-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],source)
        decoded=run([fm,'decode','pcm_vidc',48000,ch],source)
        if decoded!=ref or len(decoded)!=512: raise ValueError('VIDC reconstruction mismatch')
        cases.append(dict(channels=ch,lanes=256,coded_sha=digest(source),decoded_sha=digest(decoded)))
    print(json.dumps(dict(profile='pcm_vidc decode-only signed companding; mono/stereo 48kHz',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases),indent=2))
if __name__=='__main__': main()
