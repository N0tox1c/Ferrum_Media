#!/usr/bin/env python3
"""Real libjpeg progressive scans. Predeclared max absolute delta <=2, MAE <=1 (per native plane)."""
import argparse, hashlib, io, json, subprocess
from pathlib import Path
from PIL import Image, features
def digest(b): return hashlib.sha256(b).hexdigest()
def run(cmd,b=b'',ok=True):
    p=subprocess.run(list(map(str,cmd)),input=b,capture_output=True,timeout=45)
    if (p.returncode==0)!=ok or (not ok and p.stdout):
        raise RuntimeError(f'{cmd} exit {p.returncode}: {p.stderr[:500]!r}')
    return p.stdout
def main():
    a=argparse.ArgumentParser()
    for k in ('candidate','ffmpeg'):
        a.add_argument('--'+k,required=True,type=Path)
        a.add_argument('--'+k+'-sha',required=True)
    opt=a.parse_args();fm=opt.candidate.resolve();ff=opt.ffmpeg.resolve()
    if digest(fm.read_bytes())!=opt.candidate_sha or digest(ff.read_bytes())!=opt.ffmpeg_sha:raise ValueError('binary hash mismatch')
    if not run([ff,'-version']).startswith(b'ffmpeg version 9.1 '):raise ValueError('required FFmpeg 9.1')
    rows=[]
    for subs,w,h,q in ((0,1,1,80),(0,17,19,95),(1,7,9,65),(1,16,19,86),(2,31,29,92),(2,64,64,57)):
        source=bytes((17*x+5*y*y+(x^y)*3+11+51*k+7*k*x) % 256 for y in range(h) for x in range(w) for k in range(3))
        f=io.BytesIO();Image.frombytes('RGB',(w,h),source).save(f,'JPEG',quality=q,progressive=True,subsampling=subs)
        data=f.getvalue()
        if b'\xff\xc2' not in data or data.count(b'\xff\xda')!=10:raise ValueError('unexpected fixture')
        pix=['yuv444p','yuv422p','yuv420p'][subs]; cli=[fm,'video-decode','mjpeg',pix,w,h]
        got=run(cli,data)
        ref=run([ff,'-v','error','-nostdin','-f','mjpeg','-i','pipe:0','-frames:v','1','-pix_fmt','yuvj'+pix[3:],'-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'],data)
        delta=[abs(a-b) for a,b in zip(got,ref)]
        chroma=((w+1)//2 if subs else w)*((h+1)//2 if subs==2 else h); extent=w*h+2*chroma
        if len(got)!=extent or len(ref)!=extent or any(max(d)>2 or sum(d)>len(d) for d in (delta[:w*h],delta[w*h:w*h+chroma],delta[w*h+chroma:])):raise ValueError(f'IDCT tolerance failure: {w}x{h} max={max(delta)} sum={sum(delta)}')
        sof=data.index(b'\xff\xc2');last=data.rindex(b'\xff\xda')
        for neg in (data[:-1],data+b'\x00',data[:last]+b'\xff\xd9',data[:sof]+b'\xff\xe1\x00\x04zz'+data[sof:]):
            run(cli,neg,False)
        run(cli[:-2]+[w+1,h],data,False)
        rows.append(dict(width=w,height=h,quality=q,scans=10,pixel_format=pix,fixture_sha256=digest(data),candidate_output_sha256=digest(got),reference_output_sha256=digest(ref),samples=len(got),max_error=max(delta),sum_abs_error=sum(delta)))
    print(json.dumps(dict(profile='progressive JPEG native planar YCbCr, full precision',result='PASS',libjpeg=features.version('jpg'),cases=rows,candidate_sha256=opt.candidate_sha,ffmpeg_sha256=opt.ffmpeg_sha),indent=2))
if __name__=='__main__':main()
