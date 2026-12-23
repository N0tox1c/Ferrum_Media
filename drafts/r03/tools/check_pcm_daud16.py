#!/usr/bin/env python3
"""Independent DAUD coded-audio comparisons; no native DAUD container claim."""
import argparse,json,struct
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
    # DAUD muxer specifies 6 channels at 96000 Hz. Embed native mono/stereo
    # packets as repeated independent lanes without claiming container support.
    for ch in [1,2]:
        for off in [0,32768,65535]:
            frames=257
            values=[(off+i*131+j*731)&65535 for i in range(frames) for j in range(ch)]
            if off==0:
                values[:4]=[0,1,32768,32767]
            raw=b''.join(x.to_bytes(2,'little') for x in values)
            extended=b''.join(raw[i:i+2*ch]*(6//ch) for i in range(0,len(raw),2*ch))
            ref=run([ff,'-v','error','-f','s16le','-ar',96000,'-ac',6,'-i','pipe:0','-c:a','pcm_s24daud','-f','daud','pipe:1'],extended)
            size,marker=struct.unpack('>HH',ref[:4])
            if marker!=0x8010 or size!=frames*18 or len(ref)!=size+4: raise ValueError('unexpected DAUD extent')
            expected=b''.join(ref[i:i+ch*3] for i in range(4,len(ref),18))
            coded=run([fm,'encode','pcm_s24daud',96000,ch],raw)
            decoded=run([fm,'decode','pcm_s24daud',96000,ch],expected)
            if coded!=expected or decoded!=raw: raise ValueError('DAUD wire mismatch')
            rebuilt=ref[:4]+b''.join(coded[i:i+3*ch]*(6//ch) for i in range(0,len(coded),3*ch))
            cross=run([ff,'-v','error','-f','daud','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],rebuilt)
            if cross!=extended: raise ValueError('DAUD crossread mismatch')
            cases.append(dict(channels=ch,frames=frames,raw_sha=digest(raw),wire_sha=digest(coded)))
    print(json.dumps(dict(profile='pcm_s24daud canonical zero auxiliary bits; 96kHz mono/stereo elementary PCM',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,cases=cases),indent=2))
if __name__=='__main__': main()
