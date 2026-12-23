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
    if sha(a.fixture_generator.read_bytes())!='51ed6e2755d9e0a99607670e0783784be02bde417c933e7fc41ec5693b450983':
        raise ValueError('fixture producer mismatch')
    import struct
    cases=[]; rejected=[]
    with tempfile.TemporaryDirectory() as d:
        for i,(w,h,qp,preset) in enumerate([(32,32,20,'ultrafast'),(64,64,28,'veryfast'),(80,48,20,'medium'),(128,96,35,'fast')]):
            path=Path(d)/'frame.hevc'
            # Independent input with nonzero low two bits (not upshifted 8bit samples).
            raw=bytearray()
            for plane in range(3):
                pw,ph=(w,h) if plane==0 else (w//2,h//2)
                for y in range(ph):
                    for x in range(pw):
                        raw.extend(struct.pack('<H',64+((x*13+y*7+(x*y)%97+i*23+plane*131)%876)))
            run([a.fixture_generator,'-v','error','-y','-f','rawvideo','-video_size',f'{w}x{h}','-pix_fmt','yuv420p10le','-framerate','25','-i','pipe:0','-frames:v',1,'-c:v','libx265','-profile:v','main10','-preset',preset,'-x265-params','keyint=30:bframes=0:repeat-headers=1:frame-threads=1:pools=none:wpp=0:slices=1:log-level=error','-qp',qp,'-pix_fmt','yuv420p10le','-f','hevc',path],raw)
            data=path.read_bytes()
            info=json.loads(run([binaries['ffprobe'],'-v','error','-show_entries','stream=profile,pix_fmt,width,height','-of','json',path]))['streams'][0]
            if (info['profile'],info['pix_fmt'],info['width'],info['height'])!=('Main 10','yuv420p10le',w,h):raise ValueError('reference Main10 metadata')
            ref=run([binaries['ffmpeg'],'-v','error','-i',path,'-frames:v',1,'-pix_fmt','yuv420p10le','-f','rawvideo','pipe:1'])
            result=run([binaries['candidate'],'video-decode','hevc','yuv420p10le',w,h],data)
            if len(ref)!=w*h*3 or result!=ref or not any(v&3 for v, in struct.iter_unpack('<H',ref)):
                raise ValueError(f'not exact native 10-bit at {w}x{h}')
            cases.append({'shape':[w,h],'qp':qp,'preset':preset,'samples':len(ref)//2,'packet_sha256':sha(data),'raw_sha256':sha(ref),'result':'PASS'})
            for label,fmt,ww,dd in [('wrong-depth','yuv420p',w,data),('wrong-geometry','yuv420p10le',w+8,data),('missing-slice','yuv420p10le',w,data[:8])]:
                r=subprocess.run([str(binaries['candidate']),'video-decode','hevc',fmt,str(ww),str(h)],input=dd,capture_output=True,timeout=60)
                if r.returncode<=0 or r.stdout or b'panicked' in r.stderr:raise ValueError('invalid case not cleanly rejected: '+label)
                rejected.append({'shape':[w,h],'case':label})
    print(json.dumps({'profile':'HEVC Main10 single IDR','passed':len(cases),'binaries':pins,'fixture_generator_sha256':sha(a.fixture_generator.read_bytes()),'cases':cases,'rejected':rejected},indent=2))
if __name__=='__main__':
    try:main()
    except (ValueError,OSError,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}));sys.exit(1)
