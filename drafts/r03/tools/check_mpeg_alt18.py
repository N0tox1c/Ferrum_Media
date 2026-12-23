#!/usr/bin/env python3
"""MPEG-2 single frame I-picture alternate scan and interlaced DCT differential."""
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
    r=call(args,data)
    if r.returncode:raise ValueError(f"{args[1]} exited {r.returncode}: {r.stderr[:500]!r}")
    return r.stdout


def make(g,w,h,table,alt,field,raw,top):
    return read([g,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}',
                 '-r','25','-i','pipe:0','-frames:v','1','-q:v','3','-slices',h//16,
                 '-threads','1','-intra_vlc',table,'-alternate_scan',alt,'-flags',
                 '+ildct' if field else '-ildct','-top',top,'-c:v','mpeg2video','-f','mpeg2video','pipe:1'],raw)


def ext_pos(data):
    ext=[i+4 for i in range(len(data)-8) if data[i:i+4]==bytes.fromhex('000001b5') and data[i+4]>>4==8]
    if len(ext)!=1:raise ValueError('picture coding extension count')
    return ext[0]


def verify(data,table,alt):
    p=ext_pos(data)
    if data[p+2]&3!=3 or data[p+3]&0x40 or ((data[p+3]>>3)&1)!=table or ((data[p+3]>>2)&1)!=alt:
        raise ValueError('expected interlaced frame coding and requested scan/VLC flags')


def constructed(header,table,field,invalid=False):
    # Every non-DC scan position via escape, alternating coefficient sign,
    # explicit macroblock quantizer changes, alternating field/frame DCT.
    data=bytearray(header);sequence=0
    for row in range(2):
        data+=bytes((0,0,1,row+1))
        bits='001110' # qscale_code=7
        for col in range(16):
            use_field=field and col%2==0
            bits+='101'+str(int(use_field))+format(0 if invalid and row==col==0 else 7+(col%3),'05b')
            for k in range(6):
                bits+='100' if k<4 else '00'
                # Explicit run in [0,62]; amplitudes 2 and -2.
                bits+='000001'+format(sequence%63,'06b')+format(2 if sequence%2==0 else 4094,'012b')
                bits+='0110' if table else '10'
                sequence+=1
        bits+='0'*(-len(bits)%8)
        data+=int(bits,2).to_bytes(len(bits)//8,'big')
    return bytes(data)+bytes.fromhex('000001b7')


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
    def compare(data,w,h,table,alt,kind):
        verify(data,table,alt)
        args=[c,'video-decode','mpeg2video','yuv420p',w,h]
        ref=read([f,'-v','error','-xerror','-err_detect','explode','-f','mpegvideo','-i','pipe:0','-threads','1','-c:v','rawvideo','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],data)
        out=read(args,data)
        if len(out)!=w*h*3//2 or len(ref)!=len(out):raise ValueError('picture extent')
        peak=max(abs(x-y) for x,y in zip(out,ref))
        if peak>2:raise ValueError((table,alt,kind,peak))
        cases.append(dict(table=table,alternate_scan=alt,kind=kind,width=w,height=h,samples=len(out),
                          max_abs_error=peak,coded_sha256=sha(data),candidate_raw_sha256=sha(out),reference_raw_sha256=sha(ref)))
    for table in (0,1):
        for alt in (0,1):
            w,h=64,32
            rng=random.Random(1818)
            # Deterministic field-alternating image: top lines bright, bottom dark and texture.
            raw=bytes((180 if y%2==0 else 40)+rng.randrange(32)
                      for ww,hh in [(w,h),(w//2,h//2),(w//2,h//2)] for y in range(hh) for x in range(ww))
            for top in (0,1):
                data=make(g,w,h,table,alt,1,raw,top)
                compare(data,w,h,table,alt,f'encoder-field-texture-top{top}')
            w,h=256,32
            seed=make(g,w,h,table,alt,1,bytes([128])*(w*h*3//2),1)
            header=seed[:seed.index(bytes.fromhex('00000101'))]
            compare(constructed(header,table,False),w,h,table,alt,'all-63-AC-positions-frame-dct')
            compare(constructed(header,table,True),w,h,table,alt,'all-63-AC-positions-mixed-dct')
            args=[c,'video-decode','mpeg2video','yuv420p',w,h]
            invalid=constructed(header,table,True,True)
            r=call(args,invalid)
            if r.returncode==0 or r.stdout:raise ValueError('invalid quantiser zero accepted')
            rejected.append(f'table{table}-alt{alt}-zero-mb-quantizer')
            # Reject field picture syntax: changing picture_structure in a frame picture is not supported.
            invalid=bytearray(constructed(header,table,True));pos=ext_pos(invalid);invalid[pos+2]=(invalid[pos+2]&0xfc)|1
            r=call(args,invalid)
            if r.returncode==0 or r.stdout:raise ValueError('field picture accepted')
            rejected.append(f'table{table}-alt{alt}-field-picture')
    print(json.dumps(dict(result='PASS',passed=len(cases),cases=cases,rejected=rejected,ffmpeg_sha256=a.ffmpeg_sha,candidate_sha256=a.candidate_sha,fixture_generator_sha256=a.fixture_generator_sha),indent=2))


if __name__=='__main__':main()
