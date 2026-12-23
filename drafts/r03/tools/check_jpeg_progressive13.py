#!/usr/bin/env python3
"""Real libjpeg progressive scans. Predeclared max absolute delta <=2, MAE <=1."""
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
    for w,h,q in ((1,1,80),(2,3,95),(7,9,65),(17,19,86),(96,64,92),(127,65,57)):
        source=bytes((17*x+5*y*y+(x^y)*3+11) % 256 for y in range(h) for x in range(w))
        f=io.BytesIO();Image.frombytes('L',(w,h),source).save(f,'JPEG',quality=q,progressive=True)
        data=f.getvalue()
        if b'\xff\xc2' not in data or data.count(b'\xff\xda')!=6:raise ValueError('unexpected fixture')
        cli=[fm,'video-decode','mjpeg','gray',w,h]
        got=run(cli,data)
        ref=run([ff,'-v','error','-nostdin','-f','mjpeg','-i','pipe:0','-frames:v','1','-pix_fmt','gray','-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'],data)
        delta=[abs(a-b) for a,b in zip(got,ref)]
        if len(got)!=w*h or len(ref)!=w*h or max(delta)>2 or sum(delta)>len(delta):raise ValueError(f'IDCT tolerance failure: {w}x{h} max={max(delta)} sum={sum(delta)}')
        sof=data.index(b'\xff\xc2');last=data.rindex(b'\xff\xda')
        for neg in (data[:-1],data+b'\x00',data[:last]+b'\xff\xd9',data[:sof]+b'\xff\xe1\x00\x04zz'+data[sof:]):
            run(cli,neg,False)
        run(cli[:-2]+[w+1,h],data,False)
        rows.append(dict(width=w,height=h,quality=q,scans=6,fixture_sha256=digest(data),candidate_output_sha256=digest(got),reference_output_sha256=digest(ref),samples=len(got),max_error=max(delta),sum_abs_error=sum(delta)))
    print(json.dumps(dict(profile='progressive JPEG gray8, full precision',result='PASS',libjpeg=features.version('jpg'),cases=rows,candidate_sha256=opt.candidate_sha,ffmpeg_sha256=opt.ffmpeg_sha),indent=2))
if __name__=='__main__':main()
