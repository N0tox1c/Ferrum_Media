#!/usr/bin/env python3
"""Independent Wave09 VP8L still-image qualification. Pillow/libwebp is fixture generator only."""
import argparse, hashlib, io, json, random, subprocess, sys
from pathlib import Path
from PIL import Image, features

def need(ok,msg):
    if not ok: raise ValueError(msg)
def sha(b): return hashlib.sha256(b).hexdigest()
def run(cmd,input=None):
    p=subprocess.run(list(map(str,cmd)),input=input,capture_output=True,timeout=60)
    need(p.returncode==0,f'command failed: {p.stderr[:320]!r}')
    return p.stdout

def test(fm,ff):
    cases=[]
    for pix,mode,c in [('rgb24','RGB',3),('rgba','RGBA',4)]:
        for w,h,kind in [(1,1,'opaque'),(13,9,'palette'),(97,71,'random'),(129,33,'gradient'),(256,224,'blocks')]:
            rng=random.Random(9003+w+c)
            raw=bytearray()
            for y in range(h):
                for x in range(w):
                    if kind=='opaque':p=[37,83,191,255]
                    elif kind=='palette':p=[(x%4)*19, (x%4)*13, (x%4)*50, (x%4)*85]
                    elif kind=='random':p=[rng.randrange(256) for _ in range(4)]
                    elif kind=='gradient':p=[(x*3+y*11)%256,(x+3*y)%256,(x-y)%256,(y*11)%256]
                    else:p=[(x//17)*4,(y//11)*7,(x//17+y//11)*5,((x+y)//16*17)%256]
                    raw.extend(p[:c])
            raw=bytes(raw)
            native=run([fm,'video-encode','webp',pix,w,h],raw)
            need(native[:4]==b'RIFF' and native[8:16]==b'WEBPVP8L','native profile')
            # FFmpeg9.1 native decoder; no media is interpreted by a runtime backend.
            def oracle(data):
                return run([ff,'-v','error','-nostdin','-f','webp_pipe','-i','pipe:0','-frames:v','1',
                           '-pix_fmt',pix,'-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'],data)
            need(oracle(native)==raw,'native encoder -> FFmpeg sample mismatch')
            stream=io.BytesIO()
            Image.frombytes(mode,(w,h),raw).save(stream,'WEBP',lossless=True,quality=100,method=6,exact=True)
            external=stream.getvalue()
            need(external[8:16]==b'WEBPVP8L','fixture not simple VP8L')
            need(oracle(external)==raw,'fixture generator altered sample')
            need(run([fm,'video-decode','webp',pix,w,h],external)==raw,'external encoder -> Ferrum sample mismatch')
            cases.append({'name':f'webp:{pix}:{w}x{h}:{kind}','result':'PASS',
                          'samples':len(raw),'sample_sha256':sha(raw),'native_bytes':len(native),'reference_fixture_bytes':len(external)})
    return cases

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
    a=p.parse_args()
    binaries={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
    digests={n:sha(b.read_bytes()) for n,b in binaries.items()}
    for n,h in digests.items():need(h==getattr(a,n+'_sha'),'digest mismatch: '+n)
    for n in ('ffmpeg','ffprobe'):need(run([binaries[n],'-version']).decode().splitlines()[0].startswith(n+' version 9.1 '),'wrong oracle')
    need(features.check('webp'),'missing Pillow fixture generator WebP')
    cases=test(binaries['candidate'],binaries['ffmpeg'])
    print(json.dumps({'result':'PASS','profile':'simple-vp8l-rgb24-rgba8',
                      'binaries':digests,'fixture_libwebp':features.version('webp'),
                      'passed':len(cases),'cases':cases},indent=2))
if __name__=='__main__':
    try: main()
    except (ValueError,OSError,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}));sys.exit(1)
