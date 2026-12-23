#!/usr/bin/env python3
"""Wave11 FFV1 v0/v1 range-default YUV420p8 keyframe crossread. AVI wrapping is fixture-only."""
import argparse, hashlib,json,random,struct,subprocess,sys,tempfile
from pathlib import Path
def need(ok,msg):
    if not ok: raise ValueError(msg)
def sha(b):return hashlib.sha256(b).hexdigest()
def run(cmd,data=None):
    p=subprocess.run(list(map(str,cmd)),input=data,capture_output=True,timeout=60)
    need(p.returncode==0,f'command {cmd[1]} exited {p.returncode}: {p.stderr[:320]!r}')
    return p.stdout
def chunk(tag,b):
    return tag+struct.pack('<I',len(b))+b+(b'\0' if len(b)%2 else b'')
def avi(pkt,w,h):
    avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(pkt),w,h,0,0,0,0)
    strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',b'FFV1',0,0,0,0,1,25,0,1,len(pkt),0xffffffff,0,0,0,w,h)
    strf=struct.pack('<IiiHH4sIiiII',40,w,h,1,24,b'FFV1',w*h*3,0,0,0,0)
    hdrl=chunk(b'LIST',b'hdrl'+chunk(b'avih',avih)+chunk(b'LIST',b'strl'+chunk(b'strh',strh)+chunk(b'strf',strf)))
    movi=chunk(b'LIST',b'movi'+chunk(b'00dc',pkt))
    return chunk(b'RIFF',b'AVI '+hdrl+movi)
def packet(fp,path,w,h):
    j=json.loads(run([fp,'-v','error','-select_streams','v:0','-show_packets','-show_streams','-of','json',path]))
    s,=j['streams']; p,=j['packets']
    need((s['codec_name'],s['width'],s['height'],s['pix_fmt'])==('ffv1',w,h,'yuv420p'),'FFV1 stream')
    need('K' in p['flags'],'FFV1 keyframe')
    b=path.read_bytes(); at,n=int(p['pos']),int(p['size'])
    need(at>=0 and n>0 and at+n<=len(b),'packet framing')
    return b[at:at+n]
def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
    a=p.parse_args()
    bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
    hashes={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,h in hashes.items():need(h==getattr(a,n+'_sha'),'digest mismatch: '+n)
    for n in ('ffmpeg','ffprobe'):need(run([bins[n],'-version']).decode().splitlines()[0].startswith(n+' version 9.1 '),'wrong oracle')
    ff,fp,fm=bins['ffmpeg'],bins['ffprobe'],bins['candidate']
    cases=[]
    with tempfile.TemporaryDirectory(prefix='ffv1-wave11-') as td:
        path=Path(td)/'ref.avi'; output=Path(td)/'native.avi'
        for w,h in [(16,16),(33,29),(64,48),(129,97),(256,144)]:
            rng=random.Random(9383+w)
            n=w*h+2*((w+1)//2)*((h+1)//2)
            raw=bytes((17+i*31+i//w*7)%256 if i%7 else rng.randrange(256) for i in range(n))
            for version in (0,1):
                run([ff,'-v','error','-nostdin','-y','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}',
                    '-i','pipe:0','-frames:v','1','-c:v','ffv1','-level',version,'-coder','range_def','-slicecrc','0','-g',1,'-threads',1,path],raw)
                ref=packet(fp,path,w,h)
                actual=run([fm,'video-decode','ffv1','yuv420p',w,h],ref)
                need(actual==raw,f'FFV1 decoded samples mismatch {w}x{h} v={version}')
                native=run([fm,'video-encode','ffv1','yuv420p',w,h],raw)
                output.write_bytes(avi(native,w,h))
                need(packet(fp,output,w,h)==native,'fixture framing mismatch')
                back=run([ff,'-v','error','-nostdin','-err_detect','explode','-i',output,'-frames:v',1,'-pix_fmt','yuv420p',
                          '-c:v','rawvideo','-threads',1,'-f','rawvideo','pipe:1'])
                need(back==raw,'FFV1 native encode reference mismatch')
                cases.append({'name':f'ffv1:{w}x{h}:v{version}','result':'PASS',
                    'samples':len(actual),'sample_sha256':sha(raw),'native_bytes':len(native),'reference_bytes':len(ref)})
    print(json.dumps({'result':'PASS','profile':'ffv1-v0/v1-range-default-key-yuv420p8',
        'binaries':hashes,'passed':len(cases),'cases':cases},indent=2))
if __name__=='__main__':
    try:main()
    except (ValueError,OSError,struct.error,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}));sys.exit(1)
