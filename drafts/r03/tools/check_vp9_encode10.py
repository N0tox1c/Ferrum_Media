#!/usr/bin/env python3
"""Wave10 independent exact-geometry/profile VP9 intra encoder qualification."""
import argparse,hashlib,json,math,struct,subprocess,sys
from pathlib import Path
def need(ok,msg):
    if not ok: raise ValueError(msg)
def sha(b):return hashlib.sha256(b).hexdigest()
def run(cmd,data=None):
    p=subprocess.run(list(map(str,cmd)),input=data,capture_output=True,timeout=60)
    need(p.returncode==0,f'command {cmd[1]} exited {p.returncode}: {p.stderr[:320]!r}')
    return p.stdout
def ivf(pkt,w,h):
    return struct.pack('<4sHH4sHHIIII',b'DKIF',0,32,b'VP90',w,h,25,1,1,0)+struct.pack('<IQ',len(pkt),0)+pkt
def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
    a=p.parse_args()
    bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
    hashes={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,h in hashes.items():need(h==getattr(a,n+'_sha'),'digest mismatch: '+n)
    for n in ('ffmpeg','ffprobe'):need(run([bins[n],'-version']).decode().splitlines()[0].startswith(n+' version 9.1 '),'wrong oracle')
    ff,fm=bins['ffmpeg'],bins['candidate']
    cases=[]
    for w,h in [(16,16),(33,29),(64,48),(129,97),(256,144)]:
        cw,ch=(w+1)//2,(h+1)//2
        raw=bytes(16+(x*2+y*3)%220 for y in range(h) for x in range(w))+bytes(32+(x*3+y*2)%188 for y in range(ch) for x in range(cw))+bytes(48+(x*2-y*3)%173 for y in range(ch) for x in range(cw))
        pkt=run([fm,'video-encode','vp9','yuv420p',w,h],raw)
        data=ivf(pkt,w,h)
        ref=run([ff,'-v','error','-nostdin','-f','ivf','-i','pipe:0','-frames:v',1,'-pix_fmt','yuv420p',
                     '-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'],data)
        need(len(ref)==len(raw),'VP9 external decoder extent mismatch')
        reconstructed=run([fm,'video-decode','vp9','yuv420p',w,h],pkt)
        need(reconstructed==ref,'VP9 native/reference reconstructed sample mismatch')
        diffs=[abs(x-y) for x,y in zip(raw,ref)]
        peak=max(diffs);rms=math.sqrt(sum(d*d for d in diffs)/len(diffs))
        need(peak<=20 and rms<=3,f'VP9 quality limit peak={peak} rms={rms}')
        cases.append({'name':f'vp9-encode:{w}x{h}','result':'PASS','samples':len(ref),'recon_sha256':sha(ref),'packet_bytes':len(pkt),'peak_error':peak,'rms_error':rms})
    print(json.dumps({'result':'PASS','profile':'vp9-profile0-intra-fixed-q64','binaries':hashes,'passed':len(cases),'cases':cases},indent=2))
if __name__=='__main__':
    try:main()
    except (ValueError,OSError,struct.error,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}));sys.exit(1)
