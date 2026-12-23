#!/usr/bin/env python3
"""MPEG-2 single-I nonlinear quantiser and intra macroblock quantizer changes."""
import argparse
import hashlib
import json
import random
import subprocess
from pathlib import Path


def sha(b): return hashlib.sha256(b).hexdigest()


def call(args, data=b''):
    return subprocess.run(list(map(str, args)), input=data, capture_output=True, timeout=60)


def read(args, data=b''):
    r = call(args, data)
    if r.returncode: raise ValueError(f"{args[1]} exited {r.returncode}: {r.stderr[:500]!r}")
    return r.stdout


def make(g, w, h, q, table, nonlinear, raw):
    data = read([g, '-v', 'error', '-f', 'rawvideo', '-pix_fmt', 'yuv420p',
                 '-s', f'{w}x{h}', '-r', '25', '-i', 'pipe:0', '-frames:v', '1',
                 '-q:v', q, '-qmax', 28, '-intra_vlc', table, '-non_linear_quant', nonlinear,
                 '-slices', h//16, '-threads', '1', '-c:v', 'mpeg2video', '-f', 'mpeg2video', 'pipe:1'], raw)
    # Verify picture coding extension fields rather than assume the encoder used flags.
    ext = [i+4 for i in range(len(data)-8) if data[i:i+4]==bytes.fromhex('000001b5') and data[i+4]>>4==8]
    if len(ext)!=1 or ((data[ext[0]+3]>>4)&1)!=nonlinear or ((data[ext[0]+3]>>3)&1)!=table:
        raise ValueError('picture coding extension did not use requested quantizer and VLC flags')
    return data


def quant_picture(header, table, invalid=False):
    data = bytearray(header)
    for row in range(2):
        data += bytes((0, 0, 1, row+1))
        bits = '000010'  # slice starts with qscale code one
        for col in range(16):
            q = min(31, 16*row+col+1)
            if invalid and row==0 and col==0:
                q = 0
            bits += '101'+format(q,'05b') # address increment 1, intra_mb with quantiser change 01
            for k in range(6):
                bits += '100' if k<4 else '00' # DC delta 0
                bits += ('1000110' if table else '11010') # one positive AC (0,1), then EOB
        bits += '0'*(-len(bits)%8)
        data += int(bits,2).to_bytes(len(bits)//8,'big')
    return bytes(data)+bytes.fromhex('000001b7')


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('ffmpeg','fixture-generator','candidate'):
        p.add_argument('--'+name, type=Path,required=True)
        p.add_argument('--'+name+'-sha',required=True)
    a=p.parse_args()
    f,g,c=[p.resolve() for p in (a.ffmpeg,a.fixture_generator,a.candidate)]
    for v,h in ((f,a.ffmpeg_sha),(g,a.fixture_generator_sha),(c,a.candidate_sha)):
        if sha(v.read_bytes())!=h:raise ValueError('binary hash mismatch')
    if not read([f,'-version']).startswith(b'ffmpeg version 9.1 '): raise ValueError('reference version')
    cases=[];rejected=[]
    for table in (0,1):
        for nonlinear in (0,1):
            for q in (2,7,14,28) if nonlinear else (7,):
                w,h=64,32
                rng=random.Random(1717)
                raw=bytes(rng.randrange(256) for _ in range(w*h*3//2))
                data=make(g,w,h,q,table,nonlinear,raw)
                args=[c,'video-decode','mpeg2video','yuv420p',w,h]
                ref=read([f,'-v','error','-xerror','-err_detect','explode','-f','mpegvideo','-i','pipe:0','-threads','1','-c:v','rawvideo','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],data)
                out=read(args,data)
                if len(ref)!=len(out) or len(out)!=w*h*3//2:raise ValueError('picture extent')
                peak=max(abs(x-y) for x,y in zip(out,ref))
                if peak>2:raise ValueError((table,nonlinear,q,peak))
                cases.append(dict(table=table,nonlinear=nonlinear,q=q,width=w,height=h,samples=len(out),max_abs_error=peak,coded_sha256=sha(data),candidate_raw_sha256=sha(out),reference_raw_sha256=sha(ref)))
            # Exhaustive per-macroblock quantizer code changes, including low odd scales.
            w,h=256,32
            data=make(g,w,h,7,table,nonlinear,bytes([128])*(w*h*3//2))
            header=data[:data.index(bytes.fromhex('00000101'))]
            args=[c,'video-decode','mpeg2video','yuv420p',w,h]
            data=quant_picture(header,table)
            ref=read([f,'-v','error','-xerror','-err_detect','explode','-f','mpegvideo','-i','pipe:0','-threads','1','-c:v','rawvideo','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],data)
            out=read(args,data)
            if len(ref)!=len(out) or len(out)!=w*h*3//2:raise ValueError('picture extent')
            peak=max(abs(x-y) for x,y in zip(out,ref))
            if peak>2:raise ValueError((table,nonlinear,'macroblock quantizers',peak))
            cases.append(dict(table=table,nonlinear=nonlinear,q='all-31-macroblock-scales',width=w,height=h,samples=len(out),max_abs_error=peak,coded_sha256=sha(data),candidate_raw_sha256=sha(out),reference_raw_sha256=sha(ref)))
            r=call(args,quant_picture(header,table,True))
            if r.returncode==0 or r.stdout:raise ValueError('invalid quantiser zero accepted')
            rejected.append(f'table{table}-nonlinear{nonlinear}-zero-mb-quantizer')
    print(json.dumps(dict(result='PASS',passed=len(cases),cases=cases,rejected=rejected,ffmpeg_sha256=a.ffmpeg_sha,candidate_sha256=a.candidate_sha,fixture_generator_sha256=a.fixture_generator_sha),indent=2))


if __name__=='__main__':main()
