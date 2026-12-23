#!/usr/bin/env python3
"""Bit-exact differential of packed wire PCM through real codec SPI and FFmpeg 9.1."""
import argparse, hashlib, json, subprocess
from pathlib import Path

def digest(data):
    return hashlib.sha256(data).hexdigest()

def run(args, data=b''):
    result=subprocess.run(list(map(str,args)),input=data,capture_output=True,timeout=30)
    if result.returncode:
        raise ValueError(f"{args}: {result.stderr[:500]!r}")
    return result.stdout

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
    for fmt in ['s24be','s32be','f32be','f64be','u16le','u16be','u24le','u24be','u32le','u32be']:
        n=int(fmt[1:-2]); top=1<<(n-1); mask=2*top-1
        canonical=('s' if fmt.startswith('u') else fmt[0])+str(n)+'le'
        values=[0,1,mask-1,mask,top,top-1,top+1,0x7142]
        if fmt[0]=='f':
            frac=23 if n==32 else 52
            inf=top-(1<<frac)
            values += [inf,top|inf,inf+1,top+inf+0x324,inf+(1<<(frac-1))+35]
        values += [(0xFED2108531*i*i+0x132421*i)&mask for i in range(129)]
        for channels in [1,2]:
            lane=n//8
            blocks=values[:len(values)//channels*channels]
            raw=b''.join(x.to_bytes(lane,'little') for x in blocks)
            expected=b''.join((x^(top if fmt[0]=='u' else 0)).to_bytes(lane,'big' if fmt.endswith('be') else 'little') for x in blocks)
            def trans(inp,out,data):
                return run([ff,'-nostdin','-v','error','-f',inp,'-ar','48000','-ac',channels,'-i','pipe:0','-c:a','pcm_'+out,'-f',out,'pipe:1'],data)
            ref=trans(canonical,fmt,raw)
            coded=run([fm,'encode','pcm_'+fmt,48000,channels],raw)
            decoded=run([fm,'decode','pcm_'+fmt,48000,channels],ref)
            if not (expected==ref==coded and trans(fmt,canonical,coded)==decoded==raw):
                raise ValueError(f'{fmt} {channels}ch bit mismatch')
            cases.append(dict(codec='pcm_'+fmt,channels=channels,lanes=len(blocks),raw_sha=digest(raw),wire_sha=digest(coded)))
    print(json.dumps(dict(profile='packed mono/stereo 48kHz; raw codec only',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases),indent=2))
if __name__=='__main__': main()
