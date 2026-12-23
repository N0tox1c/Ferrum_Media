#!/usr/bin/env python3
"""Wave11 independent VP8 keyframe decode differential against FFmpeg 9.1."""
import argparse,hashlib,json,random,struct,subprocess,sys
from pathlib import Path
def need(ok,msg):
    if not ok: raise ValueError(msg)
def sha(b):return hashlib.sha256(b).hexdigest()
def run(cmd,data=None):
    p=subprocess.run(list(map(str,cmd)),input=data,capture_output=True,timeout=60)
    need(p.returncode==0,f'command {cmd[1]} exited {p.returncode}: {p.stderr[:320]!r}')
    return p.stdout
def packet(ivf,w,h):
    need(len(ivf)>=44 and ivf[:4]==b'DKIF' and ivf[8:12]==b'VP80','IVF header')
    need(struct.unpack_from('<HH',ivf,12)==(w,h),'IVF extent')
    n=struct.unpack_from('<I',ivf,32)[0]
    need(len(ivf)==44+n,'IVF not single packet')
    return ivf[44:]
def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
    p.add_argument('--fixture-generator',type=Path,required=True)
    a=p.parse_args()
    bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
    hashes={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,h in hashes.items():need(h==getattr(a,n+'_sha'),'digest mismatch: '+n)
    for n in ('ffmpeg','ffprobe'):need(run([bins[n],'-version']).decode().splitlines()[0].startswith(n+' version 9.1 '),'wrong oracle')
    ff,fm=bins['ffmpeg'],bins['candidate']
    gen=a.fixture_generator.resolve(strict=True)
    cases=[]
    for w,h in [(16,16),(33,29),(64,48),(129,97),(256,144)]:
        rng=random.Random(9383+w)
        n=w*h+2*((w+1)//2)*((h+1)//2)
        raw=bytes((17+i*31+i//w*7)%256 if i%7 else rng.randrange(256) for i in range(n))
        for quality in (10,45):
            ivf=run([gen,'-v','error','-nostdin','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}',
                '-i','pipe:0','-frames:v','1','-c:v','libvpx','-threads','1','-g',1,'-profile:v',0,
                '-crf',quality,'-qmin',quality,'-qmax',quality,'-b:v','0','-f','ivf','pipe:1'],raw)
            ref=run([ff,'-v','error','-nostdin','-f','ivf','-i','pipe:0','-frames:v',1,'-pix_fmt','yuv420p',
                     '-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'],ivf)
            actual=run([fm,'video-decode','vp8','yuv420p',w,h],packet(ivf,w,h))
            need(actual==ref,f'VP8 decoded samples mismatch {w}x{h} crf={quality}')
            cases.append({'name':f'vp8:{w}x{h}:crf={quality}','result':'PASS',
                          'samples':len(actual),'sample_sha256':sha(actual),'packet_bytes':len(packet(ivf,w,h))})
    print(json.dumps({'result':'PASS','profile':'vp8-v0-shown-key-single-packet',
        'binaries':hashes,'fixture_generator_sha256':sha(gen.read_bytes()),'passed':len(cases),'cases':cases},indent=2))
if __name__=='__main__':
    try:main()
    except (ValueError,OSError,struct.error,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}));sys.exit(1)
