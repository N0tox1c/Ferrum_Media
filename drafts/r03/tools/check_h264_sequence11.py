#!/usr/bin/env python3
"""Qualify bounded H.264 I/P closed GOP encoding with pinned FFmpeg 9.1."""
import argparse
import hashlib
import json
import math
import re
import subprocess
import sys
import tempfile
from pathlib import Path

GOP=8
MAX_FRAMES=32


def require(ok,msg):
    if not ok:
        raise ValueError(msg)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def run(argv,data=None,success=True):
    p=subprocess.run(list(map(str,argv)),input=data,capture_output=True,timeout=180)
    if success:
        require(p.returncode==0,f'exit {p.returncode}: {p.stderr[:500]!r}')
    else:
        require(p.returncode!=0 and not p.stdout,'unexpected success/nonempty output')
    return p.stdout


class Bits:
    def __init__(self,data):
        rbsp=bytearray()
        zeros=0
        for i,v in enumerate(data):
            if zeros==2 and v==3:
                require(i+1<len(data) and data[i+1]<=3,'invalid EBSP escape')
                zeros=0
                continue
            rbsp.append(v)
            zeros=min(2,zeros+1) if v==0 else 0
        self.raw=rbsp
        self.pos=0

    def read(self,n):
        require(0<=n<=32 and self.pos+n<=8*len(self.raw),'truncated RBSP syntax')
        v=0
        for _ in range(n):
            v=(v<<1)|(self.raw[self.pos//8]>>(7-self.pos%8)&1)
            self.pos+=1
        return v

    def ue(self):
        z=0
        while self.read(1)==0:
            z+=1
            require(z<=16,'unbounded Golomb prefix')
        return (1<<z)-1+self.read(z)

    def se(self):
        v=self.ue()
        return (v+1)//2 if v&1 else -(v//2)


def nal_units(data):
    matches=list(re.finditer(rb'\x00{2,3}\x01',data))
    require(matches and matches[0].start()==0,'not Annex B')
    nals=[]
    for i,m in enumerate(matches):
        end=matches[i+1].start() if i+1<len(matches) else len(data)
        nal=data[m.end():end]
        require(len(nal)>1 and not nal[0]&128 and nal[0]&96,'invalid reference NAL')
        nals.append((nal[0]&31,nal[1:]))
    return nals


def inspect_sps(body,w,h):
    b=Bits(body)
    require(b.read(8)==66 and b.read(8)&0x40 and b.read(8)<=31,'not Constrained Baseline level <=3.1')
    require(b.ue()==0 and b.ue()==0 and b.ue()==0 and b.ue()==4,'SPS id, frame number or POC syntax mismatch')
    require(b.ue()==1 and b.read(1)==0,'SPS reference count/gaps mismatch')
    require((b.ue()+1)*16==w and (b.ue()+1)*16==h and b.read(1)==1,'SPS coded geometry/field mismatch')
    require(b.read(1)==1 and b.read(1)==0 and b.read(1)==0,'SPS cropping or VUI unexpectedly present')


def inspect_pps(body):
    b=Bits(body)
    require(b.ue()==0 and b.ue()==0 and b.read(1)==0 and b.read(1)==0,'PPS id/CAVLC mismatch')
    require(b.ue()==0 and b.ue()==0 and b.ue()==0 and b.read(1)==0 and b.read(2)==0,'PPS slice group/reference/weighted mismatch')
    require(b.se()==-8 and b.se()==0 and b.se()==0,'PPS QP mismatch')
    require(b.read(1)==1 and b.read(1)==0 and b.read(1)==0,'PPS filter/prediction/redundancy mismatch')


def inspect_au(data,index,w,h):
    nals=nal_units(data)
    key=index%GOP==0
    require([tag for tag,_ in nals]==([7,8,5] if key else [1]),'unexpected AU NAL ordering')
    if key:
        inspect_sps(nals[0][1],w,h)
        inspect_pps(nals[1][1])
    b=Bits(nals[-1][1])
    require(b.ue()==0 and b.ue()%5==(2 if key else 0) and b.ue()==0,'not an I/P slice starting at MB 0')
    offset=index%GOP
    require(b.read(4)==offset,'frame_num mismatch')
    if key:
        require(b.ue()==0,'IDR id mismatch')
    require(b.read(8)==2*offset,'POC mismatch')
    if key:
        require(b.read(1)==0 and b.read(1)==0,'IDR marking mismatch')
    else:
        require(b.read(1)==0 and b.read(1)==0 and b.read(1)==0,'P reference marking mismatch')
    require(b.se()==0 and b.ue()==0 and b.se()==0 and b.se()==0,'slice QP/deblock mismatch')
    # In a CAVLC P slice, the initial mb_skip_run immediately follows
    # these header fields. Nonzero directly proves use of a reference
    # picture; all MBs skipped in the static fixture proves real prediction.
    return None if key else b.ue()


def sample(w,h,t):
    # Moving distinct luma/chroma geometry, asymmetric background and a
    # translated textured foreground. No periodic whole-frame identity.
    blocks=[]
    for p,(pw,ph) in enumerate(((w,h),(w//2,h//2),(w//2,h//2))):
        x0=(t*(2 if p else 4))%max(1,pw-8)
        y0=(t*(1 if p else 2))%max(1,ph-8)
        plane=bytearray()
        for y in range(ph):
            for x in range(pw):
                if x0<=x<x0+max(2,pw//4) and y0<=y<y0+max(2,ph//4):
                    v=165+((x*3+y*5+p*7)%51)
                else:
                    v=16+((3*x+7*y+19*p)%128)
                plane.append(v)
        blocks.append(bytes(plane))
    return b''.join(blocks)


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        parser.add_argument('--'+n,type=Path,required=True)
        parser.add_argument('--'+n+'-sha',required=True)
    a=parser.parse_args()
    bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
    pins={n:sha(path.read_bytes()) for n,path in bins.items()}
    for n,v in pins.items():
        require(v==getattr(a,n+'_sha'),'binary SHA mismatch: '+n)
    for n in ('ffmpeg','ffprobe'):
        require(run([bins[n],'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference version')
    fm,ff,fp=(bins[n] for n in ('candidate','ffmpeg','ffprobe'))
    cases=[]
    with tempfile.TemporaryDirectory(prefix='ferrum-h264-seq-') as td:
        path=Path(td)/'sequence.h264'
        for w,h,count,static in ((32,32,12,True),(16,16,2,False),(96,64,18,False),(320,240,32,False)):
            extent=w*h*3//2
            raws=[bytes([128])*extent if static else sample(w,h,t) for t in range(count)]
            raw=b''.join(raws)
            coded=run([fm,'h264-sequence-encode',w,h,count],raw)
            path.write_bytes(coded)
            probe=json.loads(run([fp,'-v','error','-f','h264','-show_streams','-show_packets','-of','json',path]))
            streams=probe['streams'];packets=probe['packets']
            require(len(streams)==1 and len(packets)==count,'stream/packet count mismatch')
            s=streams[0]
            require((s.get('codec_name'),s.get('profile'),s.get('width'),s.get('height'),s.get('pix_fmt'),s.get('has_b_frames'))
                    ==('h264','Constrained Baseline',w,h,'yuv420p',0),'stream shape/profile mismatch')
            require(all(s.get(k,'unknown')=='unknown' for k in ('color_range','color_space','color_transfer','color_primaries')),
                    'unexpected explicit color signal')
            pos=0;skips=[];sizes=[]
            for i,p in enumerate(packets):
                n=int(p['size'])
                require(int(p['pos'])==pos and n>0 and pos+n<=len(coded),'packet extent mismatch')
                require(('K' in p['flags'])==(i%GOP==0),'packet key flag mismatch')
                skips.append(inspect_au(coded[pos:pos+n],i,w,h))
                sizes.append(n);pos+=n
            require(pos==len(coded),'unaccounted coded bytes')
            if static:
                require(all(s==(w//16)*(h//16) for s in skips if s is not None),'static P-slice is not entirely predictive skipped MBs')
            decoded=run([ff,'-nostdin','-v','error','-xerror','-f','h264','-c:v','h264','-threads','1','-i',path,
                         '-map','0:v:0','-c:v','rawvideo','-threads','1','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'])
            require(len(decoded)==len(raw),'decoded picture count mismatch')
            frames=json.loads(run([fp,'-v','error','-f','h264','-show_frames','-show_entries','frame=pict_type,key_frame','-of','json',path]))['frames']
            require(len(frames)==count,'decoded frame metadata count mismatch')
            for i,f in enumerate(frames):
                key=i%GOP==0
                require((f.get('pict_type'),f.get('key_frame'))==('I' if key else 'P',int(key)),'reference decoded I/P cadence mismatch')
            # Independently measured per-picture, per-plane distortion.
            max_peak=0;max_rms=0.
            for i in range(count):
                off=i*extent
                for n in (w*h,w*h//4,w*h//4):
                    d=[x-y for x,y in zip(raw[off:off+n],decoded[off:off+n])]
                    peak=max(map(abs,d));rms=math.sqrt(sum(v*v for v in d)/n)
                    require(peak<=32 and rms<=6.0,f'picture fidelity bound exceeded frame{i}: peak={peak}, rms={rms}')
                    max_peak=max(max_peak,peak);max_rms=max(max_rms,rms);off+=n
            if static:require(decoded==raw,'flat 128 repeated reference did not reconstruct exactly')
            cases.append({'name':f'h264-sequence:{w}x{h}:{count}:{"static" if static else "motion"}',
                          'result':'PASS','frames':count,'idr_frames':(count+GOP-1)//GOP,'p_frames':count-(count+GOP-1)//GOP,
                          'initial_skip_runs':skips,'coded_packet_sizes':sizes,
                          'source_bytes':len(raw),'coded_bytes':len(coded),'max_peak':max_peak,'max_plane_rms':max_rms,
                          'source_sha256':sha(raw),'coded_sha256':sha(coded),'decoded_sha256':sha(decoded)})
        for tag,w,h,count,raw in (
            ('non-aligned',34,32,2,bytes(34*32*3)),('over-shape',336,16,1,bytes(336*16*3//2)),
            ('empty',32,32,0,b''),('over-count',16,16,MAX_FRAMES+1,bytes(16*16*3//2*(MAX_FRAMES+1))),
            ('short',32,32,2,bytes(32*32*3-1)),('trailing',32,32,1,bytes(32*32*3//2+1))):
            run([fm,'h264-sequence-encode',w,h,count],raw,success=False)
            cases.append({'name':'h264-sequence:reject-'+tag,'result':'PASS','scope':'CLI profile self-regression'})
    print(json.dumps({'scope':'H.264 Constrained Baseline fixed-QP finite closed GOP8 I/P encode, 25fps packet clock/no VUI, no B/VFR/rate control or codec-wide parity',
                      'reference_decoder':'h264','sha256':pins,'cases':cases,'passed':len(cases)},indent=2))
    return 0


if __name__=='__main__':
    try:
        sys.exit(main())
    except (ValueError,OSError,KeyError,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}))
        sys.exit(1)
