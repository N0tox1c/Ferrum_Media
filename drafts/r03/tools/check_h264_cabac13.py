#!/usr/bin/env python3
"""Independent x264 generated H264 Annex-B IDR fixtures vs FFmpeg9.1 decoder."""
import argparse,hashlib,json,subprocess,tempfile,sys
from pathlib import Path
def run(args,data=None):
    p=subprocess.run([str(x) for x in args],input=data,capture_output=True,timeout=60)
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
        for profile,w,h,qp in [(pr,w,h,qp) for pr in ('main','high') for w,h,qp in ((64,48,20),(62,46,24),(128,96,31))]:
            preset='medium'
            path=Path(d)/'frame.h264'
            run([a.fixture_generator,'-v','error','-y','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate=25','-frames:v',1,'-c:v','libx264','-profile:v',profile,'-preset',preset,'-x264-params','cabac=1:bframes=0:keyint=30:ref=1:slices=1:threads=1','-qp',qp,'-pix_fmt','yuv420p','-f','h264',path])
            data=path.read_bytes()
            info=json.loads(run([binaries['ffprobe'],'-v','error','-select_streams','v:0','-show_entries','stream=profile,pix_fmt,width,height:frame=key_frame,pict_type','-of','json',path]))
            stream,frames=info['streams'][0],info['frames']
            if stream['profile'].lower()!=profile or stream['pix_fmt']!='yuv420p' or (stream['width'],stream['height'])!=(w,h) or len(frames)!=1 or frames[0]['pict_type']!='I' or frames[0]['key_frame']!=1: raise ValueError('unexpected independent fixture metadata')
            ref=run([binaries['ffmpeg'],'-v','error','-i',path,'-frames:v',1,'-pix_fmt','yuv420p','-f','rawvideo','pipe:1'])
            result=run([binaries['candidate'],'video-decode','h264','yuv420p',w,h],data)
            if len(result)!=len(ref) or result!=ref:raise ValueError(f'not bit-exact at {w}x{h}, peak={max((abs(x-y) for x,y in zip(result,ref)),default=0)}')
            cases.append({'profile':profile,'shape':[w,h],'qp':qp,'preset':preset,'samples':len(ref),'packet_sha256':sha(data),'raw_sha256':sha(ref),'result':'PASS'})
    print(json.dumps({'profile':'H264 Annex-B Main/High CABAC single IDR; yuv420p8; aligned/right-bottom crop','passed':len(cases),'binaries':pins,'fixture_generator_sha256':sha(a.fixture_generator.read_bytes()),'cases':cases},indent=2))
if __name__=='__main__':
    try:main()
    except (ValueError,OSError,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}));sys.exit(1)
