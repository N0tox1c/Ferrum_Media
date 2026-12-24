#!/usr/bin/env python3
"""Multi-GOP registered MPEG-1/2 decoder, closed GOP with repeated sequence header."""
import argparse,json,subprocess
from pathlib import Path
from check_mpeg_residual21 import run,sha,pack,pieces,make

def split(data):
    rec=[]; accum=bytearray(); has_picture=False
    for code,chunk in pieces(data):
        if has_picture and code in (0xb3,0):
            rec.append(bytes(accum));accum.clear();has_picture=False
        accum.extend(chunk)
        if code==0: has_picture=True
    if accum:rec.append(bytes(accum))
    return rec

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('ffmpeg','fixture-generator','candidate'):
        p.add_argument('--'+n,type=Path,required=True)
        p.add_argument('--'+n+'-sha',required=True)
    a=p.parse_args()
    f,g,c=[i.resolve() for i in (a.ffmpeg,a.fixture_generator,a.candidate)]
    for v,h in ((f,a.ffmpeg_sha),(g,a.fixture_generator_sha),(c,a.candidate_sha)):
        if sha(v.read_bytes())!=h:raise ValueError('binary hash mismatch')
    if not run([f,'-version']).startswith(b'ffmpeg version 9.1 '):raise ValueError('reference version')
    cases=[];rejected=[]
    for codec in ('mpeg1video','mpeg2video'):
        w,h,n=64,64,10
        raw=b''.join(bytes(32+((x*3+y*2+t*7)%180) for ww,hh in [(w,h),(w//2,h//2),(w//2,h//2)] for y in range(hh) for x in range(ww)) for t in range(n))
        data=run([g,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:0','-frames:v',n,'-q:v','5','-slices','4','-threads','1','-g','4','-bf','0','-motion_est','0','-sc_threshold','1000000000','-flags','+cgop','-c:v',codec,'-f',codec,'pipe:1'],raw)
        rec=split(data)
        keys=[i for i,b in enumerate(rec) if b.startswith(bytes.fromhex('000001b3'))]
        if len(rec)!=n or keys!=[0,4,8]: raise ValueError(('unexpected GOP boundaries',keys,len(rec)))
        args=[c,'mpeg-packet-sequence-decode',codec,w,h,n]
        out=run(args,pack(rec))
        ref=run([f,'-v','error','-xerror','-err_detect','explode','-f','mpegvideo','-i','pipe:0','-threads','1','-c:v','rawvideo','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],data)
        assert len(out)==len(ref)==w*h*3//2*n
        peak=max(abs(i-j) for i,j in zip(out,ref))
        if peak>2:raise ValueError((codec,peak))
        cases.append(dict(codec=codec,kind='three-closed-gops',frames=n,key_indices=keys,max_abs_error=peak,coded_sha256=sha(data),candidate_raw_sha256=sha(out),reference_raw_sha256=sha(ref)))
        # Replace the active quantisation matrices at renewal. New encoded
        # segment has independent I/P pictures; no stale matrix may leak.
        extent=w*h*3//2
        custom=make(g,codec,w,h,4,raw[4*extent:8*extent],custom=True)
        changed=rec[:4]+split(custom)
        changed_data=b''.join(changed)
        assert len(changed)==8 and changed[4].startswith(bytes.fromhex('000001b3'))
        changed_out=run([c,'mpeg-packet-sequence-decode',codec,w,h,8],pack(changed))
        changed_ref=run([f,'-v','error','-xerror','-err_detect','explode','-f','mpegvideo','-i','pipe:0','-threads','1','-c:v','rawvideo','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],changed_data)
        assert len(changed_out)==len(changed_ref)==extent*8
        delta=max(abs(i-j) for i,j in zip(changed_out,changed_ref))
        if delta>2:raise ValueError((codec,'changed-matrices',delta))
        cases.append(dict(codec=codec,kind='renewed-matrices',frames=8,key_indices=[0,4],max_abs_error=delta,coded_sha256=sha(changed_data),candidate_raw_sha256=sha(changed_out),reference_raw_sha256=sha(changed_ref)))
        for kind in ('open-gop','broken-gop','nonzero-I-temporal-reference','changed-dimensions','changed-frame-rate','missing-sequence-header'):
            bad=list(rec);b=bytearray(bad[4])
            pos=b.index(bytes.fromhex('000001b8'))+7
            if kind=='open-gop': b[pos]&=~0x40
            elif kind=='broken-gop':b[pos]|=0x20
            elif kind=='nonzero-I-temporal-reference':b[b.index(bytes.fromhex('00000100'))+5]|=0x40
            elif kind=='changed-dimensions':b[5]^=0x10
            elif kind=='changed-frame-rate':b[7]=(b[7]&0xf0)|4
            else:b=b[b.index(bytes.fromhex('00000100')):]
            bad[4]=b
            r=subprocess.run(list(map(str,args)),input=pack(bad),capture_output=True,timeout=60)
            if r.returncode==0 or r.stdout:raise ValueError(('accepted invalid renewal',codec,kind))
            rejected.append(codec+':'+kind)
    print(json.dumps(dict(result='PASS',passed=len(cases),cases=cases,rejected=rejected,ffmpeg_sha256=a.ffmpeg_sha,fixture_generator_sha256=a.fixture_generator_sha,candidate_sha256=a.candidate_sha),indent=2))
if __name__=='__main__':main()
