#!/usr/bin/env python3
"""AV1 bounded low-overhead one-visible-frame OBU temporal-unit parser."""
import argparse,hashlib,json,struct,subprocess,tempfile
from pathlib import Path
from check_av1_sequence_high14 import units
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
need(pins['ffmpeg']=='6b3bba63212e6ae3632a617609e80ecb31cea45e617e2f94cf6a50d496f1a662','unqualified FFmpeg')
need(pins['ffprobe']=='4da69380320160561dc58818162fade986acf1ba6b73a6d91a12e7be37bf4678','unqualified FFprobe')
need(pins['fixture_generator']=='51ed6e2755d9e0a99607670e0783784be02bde417c933e7fc41ec5693b450983','unqualified producer')
for n in ('ffmpeg','ffprobe'):need(run([bins[n],'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference')
fm,ff,fp,gen=(bins[n] for n in ('candidate','ffmpeg','ffprobe','fixture_generator'))
cases=[];rejected=[]
chunks=[1,2,3,7,17,257,4096,65536]
def shape_raw(w,h,n,fmt,depth):
    cw=w if fmt=='yuv444p' else (w+1)//2
    ch=h if fmt=='yuv444p' else (h+1)//2
    scale=1<<(depth-8)
    vals=[(16+(x*dx+y*dy+t*3+(x%17<3)*9)%span)*scale for t in range(n) for pw,ph,span,dx,dy in [(w,h,210,2,3),(cw,ch,220,4,1),(cw,ch,190,1,5)] for y in range(ph) for x in range(pw)]
    return bytes(vals) if depth==8 else struct.pack('<'+'H'*len(vals),*vals)
def compare(name,data,fmt,expected_raw):
    with tempfile.TemporaryDirectory(prefix='ferrum-av1-parser-') as td:
        path=Path(td)/'sample.obu';path.write_bytes(data)
        probe=json.loads(run([fp,'-v','error','-f','obu','-show_packets','-show_data_hash','SHA256','-show_entries','packet=pos,size,flags,data_hash','-of','json',path]))
        expected=[(int(q['pos']),int(q['size']),int('K' in q['flags']),q['data_hash'].split(':')[1]) for q in probe['packets']]
        need(sum(x[1] for x in expected)==len(data),'reference payload coverage')
        need(len(expected)==len(units(data)), 'reference does not match explicit temporal-unit count')
        need(expected[0][2]==1,'initial key required')
        for chunk in chunks:
            transcript=run([fm,'av1-parse',chunk],data);pos=0;actual=[]
            while pos<len(transcript):
                need(len(transcript)-pos>=13,'short transcript header')
                off,size,key=struct.unpack_from('>QIB',transcript,pos);pos+=13
                need(size>0 and pos+size<=len(transcript),'transcript extent')
                payload=transcript[pos:pos+size];pos+=size
                need(payload==data[off:off+size],'payload changed')
                actual.append((off,size,key,sha(payload)))
            need(actual==expected,f'FFprobe boundaries/key flags differ {name} chunk={chunk}')
        decoded=run([ff,'-v','error','-f','obu','-c:v','libdav1d','-threads','1','-i',path,'-pix_fmt',fmt,'-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'])
        need(len(decoded)==len(expected_raw),'reference decoded frame extent')
        cases.append({'origin':name,'pictures':len(expected),'keyframes':sum(x[2] for x in expected),'bytes':len(data),
            'chunks':chunks,'fixture_sha256':sha(data),'decoded_sha256':sha(decoded)})
for fmt,depth,w,h,n in [('yuv420p',8,32,32,9),('yuv420p10le',10,34,18,8),('yuv444p',8,96,64,11),('yuv420p12le',12,34,18,5),('yuv420p',8,319,239,1)]:
    raw=shape_raw(w,h,n,fmt,depth)
    common=[gen,'-nostdin','-v','error','-f','rawvideo','-pix_fmt',fmt,'-s',f'{w}x{h}','-r',25,'-i','pipe:0','-frames:v',n,'-c:v','libaom-av1','-profile:v',1 if fmt=='yuv444p' else 2 if depth==12 else 0,'-cpu-used',8,'-threads',1,'-lag-in-frames',0,'-g',4,'-crf',30]
    if n==1:common+=['-still-picture',1]
    fixture=run(common+['-f','obu','pipe:1'],raw)
    compare('libaom:'+fmt+f':{w}x{h}/{n}',fixture,fmt,raw)
    cmd=['video-encode','av1',fmt,w,h] if n==1 else ['av1-sequence-encode'+('-high' if depth==10 else '-42012' if depth==12 else '-444' if fmt=='yuv444p' else ''),w,h,n]
    encoded=run([fm]+cmd,raw)
    compare('rav1e:'+fmt+f':{w}x{h}/{n}',encoded,fmt,raw)
    if n>1 and fmt=='yuv420p':
        sample=fixture
# Structural failures: preserve raw payload; input need not be decodable for
# prefix rejection. CLI accumulates result only on complete successful stream.
au=units(sample)
for label,b in [('missing-delimiter',sample[2:]),('initial-inter',au[1]),('empty-TD-after-frame',sample+b'\x12\x00'),
                ('truncated-frame',sample[:-1]),('unknown-OBU',b'\x12\x00\x2a\x01\x80'),
                ('nonempty-TD',b'\x12\x01\x00'),('extension-header',b'\x16\x00\x00'),
                ('unsized-header',b'\x10'),('unterminated-LEB128',b'\x12\x00\x32\x80\x80\x80\x80'),
                ('overlong-LEB128',b'\x12\x80\x00'),('over-cap',b'\x12\x00\x32\x80\x80\x20')]:
    run([fm,'av1-parse',1],b,False);rejected.append(label)
for n,v in pins.items():need(sha(bins[n].read_bytes())==v,'binary changed during check')
print(json.dumps({'scope':'AV1 low-overhead temporal delimiters; one visible I/P or reduced still frame OBU; no timing synthesis or complete bitstream validation',
    'passed':len(cases),'binaries':pins,'cases':cases,'rejected':rejected},indent=2))
