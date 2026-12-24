#!/usr/bin/env python3
"""Persistent MPEG1/2 progressive I/P packet provider differential."""
import argparse
import hashlib
import json
import random
import subprocess
from pathlib import Path


def sha(b):return hashlib.sha256(b).hexdigest()


def call(args,data=b''):
    return subprocess.run(list(map(str,args)),input=data,capture_output=True,timeout=60)


def read(args,data=b''):
    r=call(args,data)
    if r.returncode:raise ValueError(f"{args[1]} exited {r.returncode}: {r.stderr[:500]!r}")
    return r.stdout


def make(g,codec,w,h,q,count,raw,gop=12,b=0):
    return read([g,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}',
        '-r','25','-i','pipe:0','-frames:v',count,'-q:v',q,'-slices',h//16,'-threads','1',
        '-g',gop,'-bf',b,'-c:v',codec,'-f',codec,'pipe:1'],raw)


def pieces(data):
    starts=[i for i in range(len(data)-3) if data[i:i+3]==b'\0\0\1']+[len(data)]
    return [(data[i+3],data[i:j]) for i,j in zip(starts,starts[1:])]


def records(data):
    starts=[i for i in range(len(data)-3) if data[i:i+4]==bytes.fromhex('00000100')]
    if not starts:raise ValueError('missing picture')
    offsets=[0]+starts[1:]+[len(data)]
    return [data[i:j] for i,j in zip(offsets,offsets[1:])]


def pack(recs):
    return b''.join(len(p).to_bytes(4,'big')+p for p in recs)


def vectors_picture(header,w,h,mode):
    # Table B.10 short signed differential values, chosen to cover half-pel and
    # whole-pixel translation in both axes; every sample fetch remains in bounds.
    codes={0:'1',1:'010',-1:'011',2:'0010',-2:'0011',3:'00010',-3:'00011',
           4:'0000110',-4:'0000111'}
    data=bytearray(header)
    for row in range(h//16):
        data+=bytes((0,0,1,row+1))
        bits='000100' # slice qscale=2
        old=(0,0)
        for col in range(w//16):
            interior=0<row<h//16-1 and 0<col<w//16-1
            if mode=='bad_edge' and row==col==0:
                target=(-1,0)
            elif mode=='half':
                target=(1 if row%2 else -1,-1 if col%2 else 1) if interior else (0,0)
            elif mode=='whole':
                target=(2 if row%2 else -2,-2 if col%2 else 2) if interior else (0,0)
            else:target=(0,0)
            bits+='1001'+codes[target[0]-old[0]]+codes[target[1]-old[1]]
            old=target
        bits+='0'*(-len(bits)%8)
        data+=int(bits,2).to_bytes(len(bits)//8,'big')
    return bytes(data)


def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('ffmpeg','fixture-generator','candidate'):
        p.add_argument('--'+name,type=Path,required=True)
        p.add_argument('--'+name+'-sha',required=True)
    a=p.parse_args()
    f,g,c=[p.resolve() for p in (a.ffmpeg,a.fixture_generator,a.candidate)]
    for v,h in ((f,a.ffmpeg_sha),(g,a.fixture_generator_sha),(c,a.candidate_sha)):
        if sha(v.read_bytes())!=h:raise ValueError('binary hash mismatch')
    if not read([f,'-version']).startswith(b'ffmpeg version 9.1 '):raise ValueError('reference version')
    cases=[];rejected=[]
    def compare(data,w,h,codec,count,kind):
        args=[c,'mpeg-packet-sequence-decode',codec,w,h,count]
        ref=read([f,'-v','error','-xerror','-err_detect','explode','-f','mpegvideo','-i','pipe:0','-threads','1','-c:v','rawvideo','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],data)
        out=read(args,pack(records(data)))
        frame=w*h*3//2
        if len(out)!=frame*count or len(ref)!=len(out):raise ValueError('picture extent')
        peak=max(abs(x-y) for x,y in zip(out,ref))
        if peak>2:raise ValueError((codec,kind,peak))
        if kind.startswith('moving') and (out[:frame]==out[frame:2*frame] or out[frame:2*frame]==out[2*frame:3*frame]):
            raise ValueError('motion fixture is not changing reconstructed frames')
        cases.append(dict(codec=codec,kind=kind,width=w,height=h,frames=count,samples=len(out),
                          max_abs_error=peak,coded_sha256=sha(data),candidate_raw_sha256=sha(out),reference_raw_sha256=sha(ref)))
    for codec in ('mpeg1video','mpeg2video'):
        for w,h,count in [(32,32,4),(64,32,9),(64,64,3)]:
            raw=bytes([96])*(w*h)+bytes([128])*(w*h//2)
            data=make(g,codec,w,h,2,count,raw*count)
            compare(data,w,h,codec,count,'real-encoder-static-skips')
        w,h=64,64;count=3
        # First picture genuinely generated independently: deterministic textured YUV.
        rng=random.Random(1919)
        texture=bytes(rng.randrange(16,235) for _ in range(w*h*3//2))
        anchor=make(g,codec,w,h,4,1,texture)
        anchor=b''.join(chunk for code,chunk in pieces(anchor) if code!=0xb7)
        flat=bytes([128])*(w*h*3//2)
        data=make(g,codec,w,h,2,count,flat*count)
        headers=[]
        chunks=pieces(data)
        for i,(code,chunk) in enumerate(chunks):
            if code==0 and (chunk[5]>>3)&7==2:
                header=chunk
                if chunks[i+1][0]==0xb5:header+=chunks[i+1][1]
                headers.append(header)
        if len(headers)!=2:raise ValueError('expected two P headers')
        for mode in ('half','whole'):
            moving=anchor+b''.join(vectors_picture(hdr,w,h,mode) for hdr in headers)
            compare(moving,w,h,codec,count,'moving-'+mode)
        args=[c,'mpeg-packet-sequence-decode',codec,w,h,count]
        def reject(label,data,args=args):
            r=call(args,pack(records(data)))
            if r.returncode==0 or r.stdout:raise ValueError('unsupported accepted '+label)
            rejected.append(codec+':'+label)
        reject('bad-edge-motion',anchor+vectors_picture(headers[0],w,h,'bad_edge')+vectors_picture(headers[1],w,h,'whole'))
        reject('missing-frame',data[:-1])
        reject('wrong-count',data,[c,'mpeg-packet-sequence-decode',codec,w,h,2])
        bad=bytearray(data)
        ppos=bad.find(headers[0])
        bad[ppos+5]=(bad[ppos+5]&0xc7)|0x18 # B-picture
        reject('B-picture',bad)
        rec=records(data)
        for label,wrong in [
            ('merged-two-pictures',pack([rec[0]+rec[1],rec[2],rec[2]])),
            ('split-picture',pack([rec[0][:len(rec[0])//2],rec[1],rec[2]])),
            ('reordered-pictures',pack([rec[0],rec[2],rec[1]])),
            ('post-sequence-end',pack([rec[0],rec[1]+bytes.fromhex('000001b7'),rec[2]])),
            ('trailing-record',pack(rec+[rec[-1]])),
            ('oversized-length',(512*1024+1).to_bytes(4,'big')+pack(rec)),
            ('truncated-length',b'\x00\x01'),
        ]:
            p=call(args,wrong)
            if p.returncode==0 or p.stdout:raise ValueError('accepted invalid packet structure '+label)
            rejected.append(codec+':'+label)

    print(json.dumps(dict(result='PASS',passed=len(cases),cases=cases,rejected=rejected,ffmpeg_sha256=a.ffmpeg_sha,candidate_sha256=a.candidate_sha,fixture_generator_sha256=a.fixture_generator_sha),indent=2))


if __name__=='__main__':main()
