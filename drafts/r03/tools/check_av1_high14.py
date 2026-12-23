#!/usr/bin/env python3
"""Verify AV1 Main reduced-still high-depth CPU output; no FFmpeg runtime dependency."""
import argparse, json, subprocess, sys
from pathlib import Path
from check_av1_decode11 import sha, run

def need(ok,message):
    if not ok: raise ValueError(message)

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','ffprobe','fixture-generator'):
        parser.add_argument('--'+name,type=Path,required=True)
        parser.add_argument('--'+name+'-sha',required=True)
    a=parser.parse_args()
    binaries={key:getattr(a,key).resolve(strict=True) for key in ('candidate','ffmpeg','ffprobe','fixture_generator')}
    pins={key:sha(path.read_bytes()) for key,path in binaries.items()}
    for key in pins:
        need(pins[key]==getattr(a,key+'_sha'),'digest mismatch '+key)
        if key in ('ffmpeg','ffprobe'):
            need(run([binaries[key],'-version']).startswith((key+' version 9.1 ').encode()),'wrong reference')
    fm,ff,fp,gen=(binaries[key] for key in ('candidate','ffmpeg','ffprobe','fixture_generator'))
    cases=[]
    for w,h,q in ((16,16,20),(30,18,30),(64,64,28),(128,96,35)):
        b=run([gen,'-v','error','-f','lavfi','-i',f'testsrc2=size={w}x{h}:rate=25','-frames:v',1,
            '-c:v','libaom-av1','-cpu-used',8,'-still-picture',1,'-crf',q,'-pix_fmt','yuv420p10le','-threads',1,'-f','obu','pipe:1'])
        probe=json.loads(run([fp,'-v','error','-f','obu','-show_streams','-of','json','pipe:0'],b))['streams']
        need(len(probe)==1 and (probe[0]['width'],probe[0]['height'],probe[0]['pix_fmt'],probe[0]['profile'])==(w,h,'yuv420p10le','Main'),'unexpected profile')
        ref=run([ff,'-v','error','-f','obu','-c:v','libdav1d','-i','pipe:0','-pix_fmt','yuv420p10le','-f','rawvideo','pipe:1'],b)
        got=run([fm,'video-decode','av1','yuv420p10le',w,h],b)
        need(len(ref)==w*h*3 and got==ref,f'pixel mismatch {w}x{h}')
        bad=subprocess.run([str(x) for x in (fm,'video-decode','av1','yuv420p',w,h)],input=b,capture_output=True,timeout=60)
        need(bad.returncode!=0 and not bad.stdout,'wrong depth was accepted')
        cases.append({'shape':[w,h],'crf':q,'packet_sha256':sha(b),'raw_sha256':sha(ref),'bytes':len(ref),'result':'PASS'})
    print(json.dumps({'profile':'AV1 Main reduced-still 10-bit YUV420LE limited','passed':len(cases),'binaries':pins,'cases':cases},indent=2))
if __name__=='__main__':
    try:main()
    except (ValueError,OSError,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}))
        sys.exit(1)
