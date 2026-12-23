#!/usr/bin/env python3
"""AVC Annex-B aligned one-slice I/P framing differential, pinned FFmpeg9.1."""
import argparse, hashlib, json, struct, subprocess, sys, tempfile
from pathlib import Path

def sha(b):return hashlib.sha256(b).hexdigest()
def need(x,m):
    if not x:raise ValueError(m)
def run(args,data=None):
    p=subprocess.run([str(x) for x in args],input=data,capture_output=True,timeout=120)
    need(p.returncode==0,f'exit {p.returncode}: {p.stderr[:500]!r}')
    return p.stdout

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
    p.add_argument('--fixture-generator',type=Path,required=True)
    p.add_argument('--fixture-generator-sha',default='51ed6e2755d9e0a99607670e0783784be02bde417c933e7fc41ec5693b450983')
    a=p.parse_args();bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
    pins={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,v in pins.items():need(v==getattr(a,n+'_sha'),'binary pin mismatch')
    for n in ('ffmpeg','ffprobe'):need(run([bins[n],'-version']).decode().startswith(n+' version 9.1 '),'wrong reference')
    fm,ff,fp=(bins[n] for n in ('candidate','ffmpeg','ffprobe'));gen=a.fixture_generator.resolve(strict=True)
    need(sha(gen.read_bytes())==a.fixture_generator_sha,'fixture producer mismatch')
    cases=[];rejected=[];prior=None
    with tempfile.TemporaryDirectory(prefix='ferrum-avc-parser-') as td:
        path=Path(td)/'sample.h264'
        def compare(name,data,w,h,count,profile):
            path.write_bytes(data)
            probe=json.loads(run([fp,'-v','error','-f','h264','-show_streams','-show_packets','-show_data_hash','SHA256','-show_entries','packet=pos,size,flags,data_hash:stream=profile,pix_fmt,width,height,has_b_frames','-of','json',path]))
            stream=probe['streams'][0]
            need((stream['profile'],stream['pix_fmt'],stream['width'],stream['height'],stream['has_b_frames'])==(profile.capitalize(),'yuv420p',w,h,0),'reference Main/High profile')
            reference=probe['packets'];need(len(reference)==count,'FFprobe packet count')
            expect=[]
            for row in reference:
                off=int(row['pos']);size=int(row['size']);key=int('K' in row['flags'])
                expect.append((off,size,key,row['data_hash'].split(':')[1]))
            need(sum(v[1] for v in expect)==len(data),'reference payload coverage')
            need(all(key==int(i%5==0) for i,(_,_,key,_) in enumerate(expect)),'reference closed-GOP expected')
            for chunk in (1,2,3,4,5,17,257,65536):
                transcript=run([fm,'h264-parse',chunk],data);pos=0;actual=[]
                while pos<len(transcript):
                    off,size,key=struct.unpack_from('>QIB',transcript,pos);pos+=13
                    need(size>0 and pos+size<=len(transcript),'native transcript extent')
                    payload=transcript[pos:pos+size];pos+=size
                    need(payload==data[off:off+size],'payload changed')
                    actual.append((off,size,key,sha(payload)))
                need(actual==expect,f'FFprobe boundaries/key flags differ, chunk={chunk}')
            # Ensure real independently decodable sequence (not just headers).
            raw=run([ff,'-v','error','-f','h264','-i',path,'-pix_fmt','yuv420p','-f','rawvideo','pipe:1'])
            need(len(raw)==w*h*3//2*count,'reference decoded picture extent')
            cases.append({'name':name,'result':'PASS','pictures':count,'keyframes':sum(x[2] for x in expect),'bytes':len(data),
                'chunks':[1,2,3,4,5,17,257,65536],'fixture_sha256':sha(data),'decoded_sha256':sha(raw)})
        def raw(w,h,count):
            return b''.join(bytes(((10+x*2+y*3+t*4)%210+20 for y in range(h) for x in range(w)))+bytes([120+t%7])*(w*h//4)+bytes([128])*(w*h//4) for t in range(count))
        for w,h,n,aud,profile in [(30,26,12,0,"main"),(62,48,17,1,"main"),(94,66,11,0,"high"),(126,90,16,1,"high")]:
            data=run([gen,'-hide_banner','-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:0',
                '-c:v','libx264','-preset','veryfast','-tune','zerolatency','-profile:v',profile,'-threads','1',
                '-x264-params',f'cabac=1:8x8dct={int(profile=="high")}:open-gop=0:keyint=5:min-keyint=5:scenecut=0:bframes=0:ref=1:slices=1:repeat-headers=1:aud={aud}',
                '-f','h264','pipe:1'],raw(w,h,n))
            compare(f'x264:{profile}:{w}x{h}:aud{aud}',data,w,h,n,profile)
            if prior is None:prior=data
        for label,b in [('changed-configuration',prior+data),('bad-alignment',b'\x11\x00\x01\x67'),('missing-config',b'\x00\x00\x01\x41\xe0\x80'),('truncated-prefix',data+b'\x00\x00\x01'),('unsupported-nal',data+b'\x00\x00\x01\x0a\x80')]:
            q=subprocess.run([str(fm),'h264-parse','1'],input=b,capture_output=True,timeout=5)
            need(q.returncode!=0 and not q.stdout,f'{label} incorrectly emitted output');rejected.append(label)
    print(json.dumps({'scope':'AVC aligned Main/High CABAC single-slice IDR/P Annex-B AU framing (no entropy decode or PTS synthesis)','passed':len(cases),'binaries':pins,
        'fixture_generator_sha256':sha(gen.read_bytes()),'cases':cases,'rejected':rejected},indent=2))
if __name__=='__main__':
    try:main()
    except (ValueError,OSError,KeyError,struct.error,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}));sys.exit(1)
