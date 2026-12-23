#!/usr/bin/env python3
"""Independent x265 generated HEVC Annex-B IDR fixtures vs FFmpeg9.1 decoder."""
import argparse,hashlib,json,subprocess,tempfile,sys,os
from pathlib import Path
def run(args,data=None,env=None):
    p=subprocess.run([str(x) for x in args],input=data,capture_output=True,timeout=60,env=env)
    if p.returncode:raise ValueError(f"{args[0]} rc={p.returncode} {p.stderr[:500]!r}")
    return p.stdout
def sha(data):return hashlib.sha256(data).hexdigest()
def main():
    p=argparse.ArgumentParser(description=__doc__)
    for key in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+key,type=Path,required=True);p.add_argument('--'+key+'-sha',required=True)
    p.add_argument('--fixture-generator',type=Path,required=True)
    a=p.parse_args()
    binaries={key:getattr(a,key).resolve(strict=True) for key in ('candidate','ffmpeg','ffprobe')}
    pins={key:sha(path.read_bytes()) for key,path in binaries.items()}
    for key in pins:
        if pins[key]!=getattr(a,key+'_sha'):raise ValueError('digest mismatch '+key)
        if key!='candidate' and not run([binaries[key],'-version']).startswith((key+' version 9.1 ').encode()):raise ValueError('oracle version')
    cases=[]
    with tempfile.TemporaryDirectory() as d:
        for w,h,qp,preset in [(32,32,20,'ultrafast'),(64,64,28,'veryfast'),(80,48,20,'medium'),(128,96,35,'fast')]:
            path=Path(d)/'frame.hevc'
            run([a.fixture_generator,'-v','error','-y','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate=25','-frames:v',1,'-c:v','libx265','-profile:v','main','-preset',preset,'-x265-params','keyint=30:bframes=0:repeat-headers=1:frame-threads=1:pools=none:wpp=0:slices=1:log-level=error','-qp',qp,'-pix_fmt','yuv420p','-f','hevc',path])
            data=path.read_bytes()
            ref=run([binaries['ffmpeg'],'-v','error','-i',path,'-frames:v',1,'-pix_fmt','yuv420p','-f','rawvideo','pipe:1'])
            result=run([binaries['candidate'],'video-decode','hevc','yuv420p',w,h],data)
            if len(result)!=len(ref) or result!=ref:raise ValueError(f'not bit-exact at {w}x{h}, peak={max((abs(x-y) for x,y in zip(result,ref)),default=0)}')
            env=dict(os.environ)
            for name in ('RH265_NO_LF','RH265_NO_SAO','RH265_ABLATE_INTRA','RH265_ABLATE_RESIDUAL','RH265_TRACE','RH265_DBG_CU'):
                env[name]='1'
            if run([binaries['candidate'],'video-decode','hevc','yuv420p',w,h],data,env)!=ref:
                raise ValueError('ambient debug/ablation changed HEVC reconstruction')
            cases.append({'shape':[w,h],'qp':qp,'preset':preset,'samples':len(ref),'ambient_controls_invariant':True,'packet_sha256':sha(data),'raw_sha256':sha(ref),'result':'PASS'})
    print(json.dumps({'profile':'HEVC Main independent intra frames','passed':len(cases),'binaries':pins,'fixture_generator_sha256':sha(a.fixture_generator.read_bytes()),'cases':cases},indent=2))
if __name__=='__main__':
    try:main()
    except (ValueError,OSError,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}));sys.exit(1)
