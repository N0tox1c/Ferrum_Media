#!/usr/bin/env python3
"""Caller-packet-aligned VP8/VP9 visible-frame key classification vs FFprobe 9.1."""
import argparse,hashlib,json,struct,subprocess
from pathlib import Path
def sha(x):return hashlib.sha256(x).hexdigest()
def need(x,m):
    if not x:raise ValueError(m)
def run(argv,data=None,ok=True):
    p=subprocess.run(list(map(str,argv)),input=data,capture_output=True,timeout=240)
    if ok:need(p.returncode==0,f'exit {p.returncode}: {p.stderr[:500]!r}')
    else:need(p.returncode>0 and not p.stdout,'unexpected success or dirty rejection')
    return p.stdout
p=argparse.ArgumentParser(description=__doc__)
for n in ('candidate','ffmpeg','ffprobe','fixture-generator'):
    p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
a=p.parse_args()
bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe','fixture_generator')}
pins={n:sha(b.read_bytes()) for n,b in bins.items()}
for n,v in pins.items():need(v==getattr(a,n+'_sha'),'binary pin mismatch')
need(pins['ffmpeg']=='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651','unqualified FFmpeg')
need(pins['ffprobe']=='4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154','unqualified FFprobe')
need(pins['fixture_generator']=='51ed6e2755d9e0a99607670e0783784be02bde417c933e7fc41ec5693b450983','unqualified producer')
for n in ('ffmpeg','ffprobe'):need(run([bins[n],'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference')
fm,ff,fp,gen=(bins[n] for n in ('candidate','ffmpeg','ffprobe','fixture_generator'))
cases=[];rejected=[]
for codec in ('vp8','vp9'):
    for w,h,n,g in [(16,16,5,4),(64,48,9,4),(94,66,13,5)]:
        ivf=run([gen,'-v','error','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate=25','-frames:v',n,
            '-pix_fmt','yuv420p','-c:v','libvpx' if codec=='vp8' else 'libvpx-vp9',
            '-threads',1,'-auto-alt-ref',0,'-lag-in-frames',0,'-g',g,'-f','ivf','pipe:1'])
        need(ivf[:4]==b'DKIF' and ivf[8:12]==(b'VP80' if codec=='vp8' else b'VP90'),'IVF header')
        off=32;packets=[]
        while off<len(ivf):
            need(len(ivf)-off>=12,'IVF header extent')
            size,t=struct.unpack_from('<IQ',ivf,off)
            data=ivf[off+12:off+12+size]
            need(size==len(data)>0 and t==len(packets),'IVF packet extent/timing')
            packets.append((off,data));off+=12+size
        probe=json.loads(run([fp,'-v','error','-f','ivf','-i','pipe:0','-show_packets','-show_data_hash','SHA256','-show_entries','packet=pts,flags,size,pos,data_hash','-of','json'],ivf))['packets']
        need(len(probe)==len(packets)==n,'reference packet count')
        expected=[]
        for i,((off,data),q) in enumerate(zip(packets,probe)):
            need(int(q['size'])==len(data) and q['data_hash'].split(':')[1]==sha(data) and int(q['pts'])==i,'reference packet extent/hash/timing')
            # IVF demuxer position convention is supplied as caller metadata;
            # independent record traversal above establishes payload extents.
            pos=int(q['pos']);need(pos in (off,off+12),'reference IVF byte position')
            expected.append((pos,len(data),int('K' in q['flags']),sha(data)))
        wire=b''.join(struct.pack('>QI',e[0],len(d))+d for e,(_,d) in zip(expected,packets))
        out=run([fm,codec+'-parse'],wire);pos=0;actual=[]
        while pos<len(out):
            need(len(out)-pos>=13,'short transcript')
            q,size,key=struct.unpack_from('>QIB',out,pos);pos+=13;payload=out[pos:pos+size];pos+=size
            need(len(payload)==size,'payload extent');actual.append((q,size,key,sha(payload)))
        need(actual==expected and expected[0][2] and 0<sum(q[2] for q in expected)<n,'key/hash/position mismatch')
        decoded=run([ff,'-v','error','-f','ivf','-i','pipe:0','-c:v','rawvideo','-threads',1,'-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],ivf)
        need(len(decoded)==w*h*3*n//2,'independent decode extent')
        cases.append({'codec':codec,'shape':[w,h],'packets':n,'keyframes':sum(q[2] for q in expected),'payload_bytes':sum(q[1] for q in expected),'ivf_sha256':sha(ivf),'decoded_sha256':sha(decoded)})
        if n==5:
            run([fm,codec+'-parse'],wire[:-1],False);rejected.append(codec+' caller extent truncation')
            key=packets[0][1]
            damaged=(bytes([key[0]&~16])+key[1:]) if codec=='vp8' else (bytes([key[0]&~2])+key[1:])
            run([fm,codec+'-parse'],struct.pack('>QI',0,len(damaged))+damaged,False);rejected.append(codec+' hidden picture')
            run([fm,codec+'-parse'],struct.pack('>QI',0,1)+key[:1],False);rejected.append(codec+' truncated prefix')
for n,v in pins.items():need(sha(bins[n].read_bytes())==v,'binary changed during check')
print(json.dumps({'scope':'VP8/VP9 externally packet-delimited visible-frame prefix classification; no byte-stream framing, splitting or timing synthesis','passed':len(cases),'binaries':pins,'cases':cases,'rejected':rejected},indent=2))
