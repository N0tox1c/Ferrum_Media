#!/usr/bin/env python3
"""Complete signed-byte domain, both directions, mono and stereo; FFmpeg 9.1."""
import argparse, json
from pathlib import Path
from check_pcm_wire13 import digest,run

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg'):
        p.add_argument('--'+name, required=True,type=Path)
        p.add_argument('--'+name+'-sha', required=True)
    a=p.parse_args()
    fm,ff=a.candidate.resolve(),a.ffmpeg.resolve()
    for path,pin in [(fm,a.candidate_sha),(ff,a.ffmpeg_sha)]:
        if digest(path.read_bytes())!=pin: raise ValueError(f'{path} hash mismatch')
    if not run([ff,'-version']).startswith(b'ffmpeg version 9.1 '): raise ValueError('wrong oracle')
    cases=[]
    data=bytes(range(256))
    for ch in [1,2]:
        expected=bytes(x^128 for x in data)
        def trans(inp,out,src):
            return run([ff,'-nostdin','-v','error','-f',inp,'-ar','48000','-ac',ch,'-i','pipe:0','-c:a','pcm_'+out,'-f',out,'pipe:1'],src)
        ref=trans('u8','s8',data)
        coded=run([fm,'encode','pcm_s8',48000,ch],data)
        decoded=run([fm,'decode','pcm_s8',48000,ch],ref)
        if not (expected==ref==coded and trans('s8','u8',coded)==decoded==data):
            raise ValueError('S8 bit mismatch')
        cases.append(dict(channels=ch, lanes=256, raw_sha=digest(data),wire_sha=digest(expected)))
    print(json.dumps(dict(profile='pcm_s8 signed byte wire, U8 decoded lane, 48kHz mono/stereo',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases),indent=2))
if __name__=='__main__': main()
