#!/usr/bin/env python3
"""Aligned Main10 HEVC single-slice Annex-B AU framing vs pinned FFprobe 9.1."""
import argparse, hashlib, json, struct, subprocess, sys, tempfile
from pathlib import Path
def sha(x):return hashlib.sha256(x).hexdigest()
def need(x,m):
    if not x:raise ValueError(m)
def run(args,data=None):
    p=subprocess.run([str(x) for x in args],input=data,capture_output=True,timeout=90)
    need(p.returncode==0,f'exit {p.returncode}: {p.stderr[:500]!r}')
    return p.stdout
def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe','fixture-generator'):
        p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
    a=p.parse_args();bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe','fixture_generator')}
    pins={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,v in pins.items():need(v==getattr(a,n+'_sha'),'binary pin mismatch')
    for n in ('ffmpeg','ffprobe'):need(run([bins[n],'-version']).decode().startswith(n+' version 9.1 '),'wrong reference')
    fm,ff,fp,gen=(bins[n] for n in ('candidate','ffmpeg','ffprobe','fixture_generator'));cases=[];prior=None
    with tempfile.TemporaryDirectory(prefix='ferrum-hevc-parser-') as td:
        path=Path(td)/'sample.hevc'
        for w,h,n,aud in [(30,26,8,0),(62,48,13,1),(96,66,16,0),(126,90,11,1)]:
            raw=b''.join(bytes(((10+x*2+y*3+i*4)%210+20 for y in range(h) for x in range(w)))+bytes([120+i%7])*(w*h//4)+bytes([128])*(w*h//4) for i in range(n))
            raw=b''.join(struct.pack('<H',v*4+(j%4)) for j,v in enumerate(raw))
            data=run([gen,'-hide_banner','-v','error','-f','rawvideo','-pix_fmt','yuv420p10le','-s',f'{w}x{h}','-r','25','-i','pipe:0',
                '-c:v','libx265','-preset','ultrafast','-profile:v','main10','-threads','1',
                '-x265-params',f'keyint=5:min-cu-size=8:min-keyint=5:scenecut=0:bframes=0:ref=1:slices=1:repeat-headers=1:aud={aud}:open-gop=0:wpp=0:frame-threads=1:pools=none:log-level=error',
                '-f','hevc','pipe:1'],raw)
            if prior is None:prior=data
            path.write_bytes(data)
            probe=json.loads(run([fp,'-v','error','-f','hevc','-show_streams','-show_packets','-show_data_hash','SHA256','-show_entries','packet=pos,size,flags,data_hash:stream=profile,pix_fmt,width,height,coded_width,coded_height','-of','json',path]))
            stream=probe['streams'][0]
            need((stream['profile'],stream['pix_fmt'],stream['width'],stream['height'],stream['coded_width'],stream['coded_height'])==('Main 10','yuv420p10le',w,h,(w+7)//8*8,(h+7)//8*8),'reference Main10 crop metadata')
            reference=probe['packets'];need(len(reference)==n,'FFprobe packet count')
            expected=[(int(q['pos']),int(q['size']),int('K' in q['flags']),q['data_hash'].split(':')[1]) for q in reference]
            need(sum(q[1] for q in expected)==len(data),'reference payload coverage')
            for chunk in (1,2,3,4,5,17,257,65536):
                transcript=run([fm,'hevc-parse',chunk],data);pos=0;actual=[]
                while pos<len(transcript):
                    off,size,key=struct.unpack_from('>QIB',transcript,pos);pos+=13
                    need(size>0 and pos+size<=len(transcript),'transcript extent')
                    payload=transcript[pos:pos+size];pos+=size
                    need(payload==data[off:off+size],'payload changed')
                    actual.append((off,size,key,sha(payload)))
                need(actual==expected,f'FFprobe boundaries/key flags differ chunk={chunk}')
            decoded=run([ff,'-v','error','-f','hevc','-i',path,'-pix_fmt','yuv420p10le','-f','rawvideo','pipe:1'])
            need(len(decoded)==w*h*3*n,'real reference decoded frame extent')
            cases.append({'name':f'x265:{w}x{h}:aud{aud}','result':'PASS','pictures':n,'keyframes':sum(x[2] for x in expected),'bytes':len(data),
                'chunks':[1,2,3,4,5,17,257,65536],'fixture_sha256':sha(data),'decoded_sha256':sha(decoded)})
        rejected=[]
        for label,b in [('configuration-change',prior+data),('bad-alignment',b'\x11\x00\x01\x40'),('missing-config',b'\x00\x00\x01\x02\x01\xc0'),('truncated-prefix',data+b'\x00\x00\x01'),('unsupported-nal',data+b'\x00\x00\x01\x48\x01\x80')]:
            q=subprocess.run([str(fm),'hevc-parse','1'],input=b,capture_output=True,timeout=5)
            need(q.returncode!=0 and not q.stdout,f'{label} incorrectly emitted output');rejected.append(label)
    print(json.dumps({'scope':'HEVC Main10 aligned cropped single-slice IDR/TRAIL access-unit framing, not decoding or PTS synthesis','passed':len(cases),'binaries':pins,
        'cases':cases,'rejected':rejected},indent=2))
if __name__=='__main__':
    try:main()
    except (ValueError,OSError,KeyError,struct.error,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}));sys.exit(1)
