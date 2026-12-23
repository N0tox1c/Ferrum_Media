#!/usr/bin/env python3
"""Check bounded AV1 still decoder using independent libaom and FFmpeg 9.1 libdav1d."""
import argparse,hashlib,json,subprocess,tempfile,sys
from pathlib import Path
def run(args,data=None):
    p=subprocess.run([str(x) for x in args],input=data,capture_output=True,timeout=60)
    if p.returncode:raise ValueError(f"{args[0]} rc={p.returncode} {p.stderr[:500]!r}")
    return p.stdout
def sha(data):return hashlib.sha256(data).hexdigest()
def compare(fm,ff,obu,w,h,path):
    path.write_bytes(obu)
    ref=run([ff,'-v','error','-c:v','libdav1d','-i',path,'-frames:v',1,'-pix_fmt','yuv420p','-f','rawvideo','pipe:1'])
    result=run([fm,'video-decode','av1','yuv420p',w,h],obu)
    if len(result)!=len(ref) or result!=ref:raise ValueError(f'not bit-exact at {w}x{h}, peak={max((abs(x-y) for x,y in zip(result,ref)),default=0)}')
    return {'shape':[w,h],'samples':len(ref),'packet_sha256':sha(obu),'raw_sha256':sha(ref),'result':'PASS'}
def main():
    p=argparse.ArgumentParser(description=__doc__)
    for key in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+key,type=Path,required=True);p.add_argument('--'+key+'-sha',required=True)
    p.add_argument('--fixture-generator',type=Path,required=True)
    # Isolated probe may have no encoder; the integrated checker defaults to both.
    p.add_argument('--decoder-only',action='store_true')
    a=p.parse_args()
    binaries={key:getattr(a,key).resolve(strict=True) for key in ('candidate','ffmpeg','ffprobe')}
    pins={key:sha(path.read_bytes()) for key,path in binaries.items()}
    for key in pins:
        if pins[key]!=getattr(a,key+'_sha'):raise ValueError('digest mismatch '+key)
        if key!='candidate' and not run([binaries[key],'-version']).decode().splitlines()[0].startswith(key+' version 9.1 '):raise ValueError('oracle version')
    cases=[]
    with tempfile.TemporaryDirectory() as d:
        path=Path(d)/'frame.obu'; verify=Path(d)/'verify.obu'
        for w,h,crf in [(16,16,20),(30,18,30),(64,64,28),(128,96,35)]:
            run([a.fixture_generator,'-v','error','-y','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate=25','-frames:v',1,'-c:v','libaom-av1','-cpu-used',8,'-still-picture',1,'-crf',crf,'-pix_fmt','yuv420p','-threads',1,'-f','obu',path])
            cases.append({'origin':'independent-libaom','crf':crf,**compare(binaries['candidate'],binaries['ffmpeg'],path.read_bytes(),w,h,verify)})
        if not a.decoder_only:
            for w,h in [(32,32),(62,46),(128,64)]:
                raw=bytes((17+i*13+i//5)&255 for i in range(w*h*3//2))
                obu=run([binaries['candidate'],'video-encode','av1','yuv420p',w,h],raw)
                cases.append({'origin':'Ferrum-rav1e-still','input_sha256':sha(raw),**compare(binaries['candidate'],binaries['ffmpeg'],obu,w,h,verify)})
    print(json.dumps({'profile':'AV1 Main reduced-still independent decode','passed':len(cases),'binaries':pins,'fixture_generator_sha256':sha(a.fixture_generator.read_bytes()),'cases':cases},indent=2))
if __name__=='__main__':
    try:main()
    except (ValueError,OSError,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}));sys.exit(1)
