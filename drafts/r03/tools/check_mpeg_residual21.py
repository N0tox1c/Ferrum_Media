#!/usr/bin/env python3
"""Persistent MPEG-1/2 progressive I/P with coded residual & intra refresh."""
import argparse,hashlib,json,random,subprocess
from pathlib import Path


def sha(b):return hashlib.sha256(b).hexdigest()
def run(args,data=b''):
    r=subprocess.run(list(map(str,args)),input=data,capture_output=True,timeout=60)
    if r.returncode:raise ValueError(f"{args[1]} exited {r.returncode}: {r.stderr[:500]!r}")
    return r.stdout
def make(g,codec,w,h,n,raw,table=0,nonlinear=0,custom=False):
    opts=['-intra_vlc',str(table),'-non_linear_quant',str(nonlinear),'-qmax','28'] if codec=='mpeg2video' else []
    if custom:
        opts+=['-intra_matrix',','.join(str(8+i%17) for i in range(64)),
               '-inter_matrix',','.join(str(10+i%23) for i in range(64))]
    return run([g,'-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}',
        '-r','25','-i','pipe:0','-frames:v',n,'-q:v','5','-slices',h//16,'-threads','1',
        '-g','12','-bf','0','-motion_est','0','-sc_threshold','1000000000',*opts,
        '-c:v',codec,'-f',codec,'pipe:1'],raw)
def pieces(data):
    starts=[i for i in range(len(data)-3) if data[i:i+3]==bytes.fromhex('000001')]+[len(data)]
    return [(data[i+3],data[i:j]) for i,j in zip(starts,starts[1:])]
def records(data):
    starts=[i for i in range(len(data)-3) if data[i:i+4]==bytes.fromhex('00000100')]
    if not starts:raise ValueError('missing picture')
    offsets=[0]+starts[1:]+[len(data)]
    return [data[i:j] for i,j in zip(offsets,offsets[1:])]
def pack(recs):return b''.join(len(p).to_bytes(4,'big')+p for p in recs)
# Normative H.262, Annex B Table B.9. Deliberately encode pattern value
# to code independently from the Rust decoder's prefix-oriented match.
CBP={60:'111',35:'00011100',4:'1101',13:'00011011',8:'1100',49:'00011010',16:'1011',21:'00011001',32:'1010',41:'00011000',12:'10011',14:'00010111',48:'10010',50:'00010110',20:'10001',22:'00010101',40:'10000',42:'00010100',28:'01111',15:'00010011',44:'01110',51:'00010010',52:'01101',23:'00010001',56:'01100',43:'00010000',1:'01011',25:'00001111',61:'01010',37:'00001110',2:'01001',26:'00001101',62:'01000',38:'00001100',24:'001111',29:'00001011',36:'001110',45:'00001010',3:'001101',53:'00001001',63:'001100',57:'00001000',5:'0010111',30:'00000111',9:'0010110',46:'00000110',17:'0010101',54:'00000101',33:'0010100',58:'00000100',6:'0010011',31:'000000111',10:'0010010',47:'000000110',18:'0010001',55:'000000101',34:'0010000',59:'000000100',7:'00011111',27:'000000011',11:'00011110',39:'000000010',19:'00011101'}
assert len(CBP)==63 and sorted(CBP)==list(range(1,64))
def p_picture(header,codec,w,h,mode,table=0,invalid=False):
    data=bytearray(header)
    for row in range(h//16):
        data+=bytes((0,0,1,row+1))
        bits='001110'  # slice qscale=7
        for col in range(w//16):
            idx=row*(w//16)+col
            if mode=='intra':
                bits+='100011' # address inc 1, intra macroblock 00011
                for k in range(6):
                    bits+='100' if k<4 else '00' # intra DC delta 0 -> 128
                    bits+=('1000110' if table else '11010') # positive AC + EOB
                continue
            cbp=idx%63+1
            if invalid and idx==0:
                cbp_bits='000000001' # forbidden CBP zero in 420
            else:cbp_bits=CBP[cbp]
            if mode=='quant':
                bits+='100001'+format(2+(idx%29),'05b') # address inc 1, no MC coded quant
            elif mode=='forward':
                bits+='1111'  # address inc 1, forward+pattern type 1, zero mv x/y
            else:
                bits+='101' # address inc 1, no MC coded
            bits+=cbp_bits
            for k in range(6):
                if cbp&(1<<(5-k)):
                    # first non-intra coeff 1s; additional (0,1) 11s, then EOB.
                    # Deliberately vary sign and use every one of six block mask bits.
                    bits+='1'+str((idx+k)%2)+'11'+str((idx+k+1)%2)+'10'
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
    if not run([f,'-version']).startswith(b'ffmpeg version 9.1 '):raise ValueError('reference version')
    cases=[];rejected=[]
    def compare(data,w,h,codec,count,kind):
        rec=records(data)
        if len(rec)!=count:raise ValueError('expected packet count')
        codes=[(d[d.index(bytes.fromhex('00000100'))+5]>>3)&7 for d in rec]
        if codes!=[1]+[2]*(count-1):raise ValueError('not initial I and actual P')
        args=[c,'mpeg-packet-sequence-decode',codec,w,h,count]
        ref=run([f,'-v','error','-xerror','-err_detect','explode','-f','mpegvideo','-i','pipe:0',
                 '-threads','1','-c:v','rawvideo','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],data)
        out=run(args,pack(rec));n=w*h*3//2
        if len(ref)!=len(out) or len(out)!=n*count:raise ValueError('picture extent')
        peak=max(abs(x-y) for x,y in zip(out,ref))
        if peak>2:raise ValueError((codec,kind,peak))
        if out[:n]==out[n:2*n]:raise ValueError('reference reconstruction did not change')
        cases.append(dict(codec=codec,kind=kind,width=w,height=h,frames=count,samples=len(out),
                          max_abs_error=peak,coded_sha256=sha(data),candidate_raw_sha256=sha(out),reference_raw_sha256=sha(ref)))
    for codec in ('mpeg1video','mpeg2video'):
        w=h=64;n=5
        for kind in ('flat-change','texture-change','noise-change'):
            rng=random.Random(12345);raw=b''
            for t in range(n):
                if kind=='flat-change':fr=bytes([96+t*8])*(w*h)+bytes([128+t*2])*(w*h//2)
                elif kind=='texture-change':fr=bytes(40+((x*3+y*2)%128)+t*5 for ww,hh in [(w,h),(w//2,h//2),(w//2,h//2)] for y in range(hh) for x in range(ww))
                else:fr=bytes(rng.randrange(16,235) for _ in range(w*h*3//2))
                raw+=fr
            compare(make(g,codec,w,h,n,raw),w,h,codec,n,'real-'+kind)
            if kind=='texture-change':
                compare(make(g,codec,w,h,n,raw,custom=True),w,h,codec,n,'real-custom-matrix-'+kind)
        w,h=256,64;n=2
        for table,nonlinear in ((0,0),(1,1)) if codec=='mpeg2video' else ((0,0),):
            raw=bytes([96])*(w*h)+bytes([128])*(w*h//2)
            seed=make(g,codec,w,h,n,raw*n,table,nonlinear)
            chunks=pieces(seed)
            rec=records(seed)
            first=rec[0]
            hdr=rec[1][:rec[1].index(bytes.fromhex('00000101'))]
            for mode in ('no-motion','forward','quant','intra'):
                data=first+p_picture(hdr,codec,w,h,mode,table)
                compare(data,w,h,codec,n,f'authored-{mode}-vlc{table}-nonlinear{nonlinear}')
            bad=first+p_picture(hdr,codec,w,h,'no-motion',table,True)
            r=subprocess.run([str(c),'mpeg-packet-sequence-decode',codec,str(w),str(h),str(n)],input=pack(records(bad)),capture_output=True,timeout=60)
            if r.returncode==0 or r.stdout:raise ValueError('accepted CBP=0')
            rejected.append(f'{codec}-vlc{table}-nonlinear{nonlinear}:forbidden-zero-CBP')
    print(json.dumps(dict(result='PASS',passed=len(cases),cases=cases,rejected=rejected,ffmpeg_sha256=a.ffmpeg_sha,candidate_sha256=a.candidate_sha,fixture_generator_sha256=a.fixture_generator_sha),indent=2))
if __name__=='__main__':main()
