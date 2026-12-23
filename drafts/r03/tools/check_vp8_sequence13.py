#!/usr/bin/env python3
"""libvpx generated sequences, independent FFmpeg 9.1 decoder, exact visible planes."""
import argparse, hashlib, json, struct, subprocess
from pathlib import Path


def run(cmd,data=None,reject=False):
    p=subprocess.run(list(map(str,cmd)),input=data,capture_output=True,timeout=80)
    if (p.returncode!=0)!=reject or (reject and p.stdout):
        raise ValueError(f'{cmd}: unexpected result: {p.returncode} {p.stderr[:320]!r}')
    return p.stdout


def sha(x): return hashlib.sha256(x).hexdigest()


def cases(fm,ff,gen):
    out=[]
    for w,h,n,g in ((16,16,5,9),(63,47,9,4),(96,64,16,6),(160,120,23,10),(320,240,32,12)):
        raw=b''.join(bytes(((x+t*4)^(y+t*2))*7%191+32 for y in range(ph) for x in range(pw))
                     for t in range(n) for pw,ph in [(w,h),((w+1)//2,(h+1)//2),((w+1)//2,(h+1)//2)])
        ivf=run([gen,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:0','-frames:v',n,'-c:v','libvpx','-threads','1','-deadline','good','-cpu-used','0','-g',g,'-lag-in-frames','0','-auto-alt-ref','0','-f','ivf','pipe:1'],raw)
        if ivf[:4]!=b'DKIF' or ivf[8:12]!=b'VP80': raise ValueError('generator codec')
        frames=[];p=32
        while p<len(ivf):
            size,t=struct.unpack_from('<IQ',ivf,p);p+=12
            if t!=len(frames) or not 1<=size<=len(ivf)-p: raise ValueError('fixture framing')
            frames.append(ivf[p:p+size]);p+=size
        key=[i for i,f in enumerate(frames) if f[0]&1==0];inter=[i for i in range(n) if i not in key]
        if len(frames)!=n or 0 not in key or not inter: raise ValueError('fixture lacks key/predictive frames')
        packed=lambda fs: b''.join(struct.pack('>I',len(f))+f for f in fs)
        cli=[fm,'vp8-sequence-decode',w,h]
        decoded=run(cli+[n],packed(frames));oracle=run([ff,'-v','error','-f','ivf','-i','pipe:0','-threads','1','-pix_fmt','yuv420p','-c:v','rawvideo','-f','rawvideo','pipe:1'],ivf)
        if len(oracle)!=len(raw) or decoded!=oracle: raise ValueError(f'{w}x{h}!=oracle')
        for bad in ([frames[inter[0]]],[frames[0][:10]], [bytes([frames[0][0]&~16])+frames[0][1:]]):
            run(cli+[len(bad)],packed(bad),True)
        out.append(dict(width=w,height=h,frames=n,key_positions=key,inter=len(inter),samples=len(oracle),input_sha256=sha(ivf),output_sha256=sha(oracle)))
    return out


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','generator'):
        p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
    a=p.parse_args();paths={k:getattr(a,k).resolve(strict=True) for k in ('candidate','ffmpeg','generator')}
    digests={k:sha(v.read_bytes()) for k,v in paths.items()}
    if not all(v==getattr(a,k+'_sha') for k,v in digests.items()):raise ValueError('binary hash mismatch')
    if not run([paths['ffmpeg'],'-version']).startswith(b'ffmpeg version 9.1 '):raise ValueError('required FFmpeg 9.1')
    print(json.dumps(dict(profile='VP8 shown v0 fixed geometry, 25fps',result='PASS',binaries=digests,cases=cases(*paths.values())),indent=2))
if __name__=='__main__':main()
