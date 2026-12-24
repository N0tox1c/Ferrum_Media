#!/usr/bin/env python3
"""Compare persistent MPEG 4:2:0 progressive I/P forward prediction with FFmpeg 9.1."""
import argparse, json, subprocess
from pathlib import Path
from check_mpeg_residual21 import make, pack, pieces, records, run, sha


def bits_bytes(bits):
    bits += '0' * (-len(bits) % 8)
    return int(bits, 2).to_bytes(len(bits)//8,'big')


def controlled(seed, codec, width, height, full):
    first, p = records(seed)
    units = pieces(p)
    fc = [4, 3] if codec=='mpeg2video' else [3, 3]
    header = bytearray()
    for typ, data in units:
        if typ not in (0, 0xb5):
            break
        bits=''.join(format(v,'08b') for v in data[4:])
        if typ==0 and codec=='mpeg1video':
            bits=bits[:29]+str(int(full))+format(fc[0],'03b')+bits[33:]
        elif typ==0xb5:
            bits=bits[:4]+''.join(format(v,'04b') for v in fc)+bits[12:]
        header+=data[:4]+bits_bytes(bits)
    for row in range(height//16):
        header+=bytes((0,0,1,row+1))
        bits='001110'
        pred=[0,0]
        for col in range(width//16):
            bits+='1001'  # inc 1, forward-only
            for axis, f in enumerate(fc):
                # Alternating extremes in interior macroblocks force differential
                # wrap while keeping each actual predicted block inside the image.
                lim=16<<(f-1)
                val=0
                if axis==0 and 5<=col<=10: val=(lim-1 if col%2 else -lim)
                if axis==1 and row in (1,2): val=(9 if col%2 else -13)
                delta=(val-pred[axis]+lim)%(2*lim)-lim
                pred[axis]=val
                if delta==0: bits+='1'; continue
                mag=((abs(delta)-1)>>(f-1))+1
                codes=['','01','001','0001','000011','0000101','0000100','0000011','000001011','000001010','000001001','0000010001','0000010000','0000001111','0000001110','0000001101','0000001100']
                bits+=codes[mag]+str(int(delta<0))+format((abs(delta)-1)% (1<<(f-1)),f'0{f-1}b')
        header+=bits_bytes(bits)
    return first+header


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('ffmpeg','fixture-generator','candidate'):
        parser.add_argument('--'+name,required=True,type=Path)
        parser.add_argument('--'+name+'-sha',required=True)
    a=parser.parse_args()
    f,g,c=[p.resolve() for p in (a.ffmpeg,a.fixture_generator,a.candidate)]
    for p,s in [(f,a.ffmpeg_sha),(g,a.fixture_generator_sha),(c,a.candidate_sha)]:
        if sha(p.read_bytes())!=s: raise ValueError('binary hash mismatch')
    if not run([f,'-version']).startswith(b'ffmpeg version 9.1 '): raise ValueError('reference version')
    rows=[]; rejections=[]
    for codec in ('mpeg1video','mpeg2video'):
        w,h=256,64
        def frame(t):
            return bytes((24+((x+t*8)*3+y*5+((x+t*8)//8)*7)%196) for ww,hh in [(w,h),(w//2,h//2),(w//2,h//2)] for y in range(hh) for x in range(ww))
        seed=make(g,codec,w,h,2,frame(0)*2)
        real=run([g,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:0','-frames:v','3','-q:v','5','-slices','4','-threads','1','-bf','0','-g','12','-sc_threshold','1000000000','-c:v',codec,'-f',codec,'pipe:1'],b''.join(frame(t) for t in range(3)))
        tests=[('encoder-ip-motion',real),('wide-motion-wrap',controlled(seed,codec,w,h,False))]
        if codec=='mpeg1video': tests.append(('full-pel-wide-wrap',controlled(seed,codec,w,h,True)))
        for kind,data in tests:
            packets=records(data)
            assert [(p[p.index(b'\0\0\1\0')+5]>>3)&7 for p in packets]==[1]+[2]*(len(packets)-1)
            ref=run([f,'-v','error','-xerror','-err_detect','explode','-f','mpegvideo','-i','pipe:0','-threads','1','-c:v','rawvideo','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],data)
            out=run([c,'mpeg-packet-sequence-decode',codec,w,h,len(packets)],pack(packets))
            n=w*h*3//2
            assert len(out)==len(ref)==len(packets)*n and ref[:n]!=ref[n:2*n]
            peak=max(abs(i-j) for i,j in zip(out,ref))
            if peak>2: raise ValueError((codec,kind,peak))
            rows.append(dict(codec=codec,kind=kind,frames=len(packets),max_abs_error=peak,coded_sha256=sha(data),candidate_raw_sha256=sha(out),reference_raw_sha256=sha(ref)))
        packet=bytearray(records(seed)[1]); first=records(seed)[0]
        if codec=='mpeg1video':
            idx=packet.index(bytes.fromhex('00000100'))+4
            bits=''.join(format(v,'08b') for v in packet[idx:idx+5])
            packet[idx:idx+5]=bits_bytes(bits[:30]+'000'+bits[33:])
        else:
            idx=packet.index(bytes.fromhex('000001b5'))+4
            packet[idx]&=0xf0
        neg=subprocess.run([str(c),'mpeg-packet-sequence-decode',codec,str(w),str(h),'2'],input=pack([first,packet]),capture_output=True,timeout=60)
        if neg.returncode==0 or neg.stdout: raise ValueError('reserved f_code accepted or partial frame output')
        rejections.append(dict(codec=codec,kind='zero-forward-f-code',exit_code=neg.returncode))
    print(json.dumps(dict(result='PASS',passed=len(rows),cases=rows,rejected=rejections,fixture_generator_sha256=a.fixture_generator_sha,ffmpeg_sha256=a.ffmpeg_sha,candidate_sha256=a.candidate_sha),indent=2))


if __name__=='__main__': main()
