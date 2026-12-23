#!/usr/bin/env python3
"""Independent libwebp lossy fixtures; compare every native YUV420 sample to FFmpeg 9.1."""
import argparse, hashlib, io, json, subprocess
from pathlib import Path
from PIL import Image, features


def run(cmd, data=None, success=True):
    p = subprocess.run([str(x) for x in cmd], input=data, capture_output=True, timeout=60)
    if (p.returncode == 0) != success or (not success and p.stdout):
        raise ValueError(f'{cmd}: unexpected exit {p.returncode}: {p.stderr[:256]!r}')
    return p.stdout


def sha(b):
    return hashlib.sha256(b).hexdigest()


def main():
    ap = argparse.ArgumentParser(description=__doc__)
    for key in ('candidate','ffmpeg'):
        ap.add_argument('--'+key,type=Path,required=True)
        ap.add_argument('--'+key+'-sha',required=True)
    a=ap.parse_args()
    fm, ff = a.candidate.resolve(strict=True), a.ffmpeg.resolve(strict=True)
    if sha(fm.read_bytes()) != a.candidate_sha or sha(ff.read_bytes()) != a.ffmpeg_sha:
        raise ValueError('binary hash mismatch')
    if not run([ff,'-version']).startswith(b'ffmpeg version 9.1 '):
        raise ValueError('required FFmpeg 9.1')
    rows=[]
    for w,h,q in ((1,1,80),(2,3,85),(15,17,51),(32,48,80),(97,71,91),(128,96,60)):
        src=bytes((17*x + 5*y*y + 37*k + (x^y)*(3+k)) % 256 for y in range(h) for x in range(w) for k in range(3))
        f=io.BytesIO(); Image.frombytes('RGB',(w,h),src).save(f,'WEBP',lossless=False,quality=q,method=4)
        data=f.getvalue()
        if data[8:16]!=b'WEBPVP8 ': raise ValueError('not simple lossy WebP')
        cli=[fm,'video-decode','webp','yuv420p',w,h]
        ref=run([ff,'-v','error','-nostdin','-f','webp_pipe','-i','pipe:0','-frames:v','1','-pix_fmt','yuv420p','-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'],data)
        result=run(cli,data)
        if len(ref)!=w*h+2*((w+1)//2)*((h+1)//2) or result!=ref: raise ValueError(f'plane difference {w}x{h}')
        for malformed in (data[:-1], data+b'\0', data[:12]+b'VP8X'+data[16:]):
            run(cli,malformed,False)
        rows.append(dict(width=w,height=h,quality=q,fixture_sha256=sha(data),decoded_sha256=sha(ref),samples=len(ref)))
    print(json.dumps(dict(profile='simple lossy WebP→YUV420P',result='PASS',fixture_libwebp=features.version('webp'),cases=rows,candidate_sha256=a.candidate_sha,ffmpeg_sha256=a.ffmpeg_sha),indent=2))

if __name__=='__main__': main()
