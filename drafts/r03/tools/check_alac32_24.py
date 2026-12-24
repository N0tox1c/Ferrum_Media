#!/usr/bin/env python3
"""Authored ALAC32 mono escape / Rice order 0/31 vs native FFmpeg 9.1 decode.
Pinned encoder always narrows to 24 and stereo 32 is rejected by reference;
this is a decode-only elementary packet profile.
"""
import argparse,json,struct,tempfile,random,subprocess
from pathlib import Path
from check_wave06 import run,sha,need,caf_alac,hexdump

def cookie(frames,rate,ch=1):
    return struct.pack('>IBBBBBBHIII',frames,0,32,40,255,14,ch,0,0,0,rate)
def packet(samples,frames,mode,shift,order,ch=1):
    n=len(samples)//ch
    b=f'{ch-1:03b}'+'0'*16+str(int(n!=frames))+f'{shift//8:02b}'+str(int(mode=='escape'))
    if n!=frames:b+=f'{n:032b}'
    if mode=='escape':
        b+=''.join(f'{v&0xffffffff:032b}' for v in samples)
    else:
        b+='0'*16+'0000'+'0110'+'000'+f'{order:05b}'+'0'*(16*order)
        if shift:b+=''.join(f'{v&((1<<shift)-1):0{shift}b}' for v in samples)
        last=0;w=32-shift
        for v in samples:
            v>>=shift
            e=(v-last)&((1<<w)-1);last=v if order==31 else 0
            e=(e^(1<<(w-1)))-(1<<(w-1))
            e=(e<<1)^(e>>31)
            b+='1'*9+f'{e:0{w}b}'
    b+='111';b+='0'*(-len(b)%8)
    return int(b,2).to_bytes(len(b)//8,'big')
def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+n,required=True,type=Path);p.add_argument('--'+n+'-sha',required=True)
    opt=p.parse_args();fm,ff,fp=(getattr(opt,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
    for b,n in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
        need(sha(b.read_bytes())==getattr(opt,n+'_sha'),'pin mismatch')
        if n!='candidate':need(run([b,'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference')
    cases=[];rejected=[]
    with tempfile.TemporaryDirectory() as td:
        carrier=Path(td)/'sample.caf'
        for rate in (8000,48000):
            for mode,shift,order in [('escape',0,0)]+[('rice',s,o) for s in (0,8,16) for o in (0,31)]:
                for n,frames in ((64,64),(171,256)):
                    rng=random.Random(1376+n);samples=[-2147483648,2147483647,-123456789,12345,-1,0,1]+[rng.randint(-2**31,2**31-1) for _ in range(n-7)]
                    cfg=cookie(frames,rate);q=packet(samples,frames,mode,shift,order)
                    raw=struct.pack('<'+'i'*n,*samples);carrier.write_bytes(caf_alac(cfg,[q],n))
                    info=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_data','-of','json',carrier]))
                    need(info['streams'][0]['bits_per_raw_sample']=='32' and len(info['packets'])==1 and hexdump(info['packets'][0]['data'])==q,'carrier mismatch')
                    expected=run([ff,'-v','error','-i',carrier,'-c:a','pcm_s32le','-f','s32le','pipe:'])
                    actual=run([fm,'alac-decode',rate,1,n,-7],struct.pack('>I',len(cfg))+cfg+q)
                    need(expected==actual==raw,f'PCM32 mismatch {rate=} {mode=} {shift=} {order=} {n=}')
                    cases.append(dict(rate=rate,mode=mode,shift=shift,order=order,frames=n,configured_frames=frames,pcm_sha256=sha(raw)))
        cfg=cookie(64,48000);q=packet(samples[:64],64,'escape',0,0)
        for label,command,c,payload in [
            ('stereo32',['alac-decode','48000','2','64','0'],cookie(64,48000,2),packet(samples[:128],64,'escape',0,0,2)),
            ('encode32',['alac-encode','48000','1','0'],cfg,bytes(64*4)),
            ('wrong_duration',['alac-decode','48000','1','63','0'],cfg,q),
            ('truncated',['alac-decode','48000','1','64','0'],cfg,q[:-1]),
            ('trailing',['alac-decode','48000','1','64','0'],cfg,q+b'\0'),
            ('unsupported_order',['alac-decode','48000','1','64','0'],cfg,packet(samples[:64],64,'rice',0,1)),
            ('short_order31',['alac-decode','48000','1','4','0'],cookie(4,48000),packet(samples[:4],4,'rice',8,31))]:
            r=subprocess.run([fm,*command],input=struct.pack('>I',len(c))+c+payload,capture_output=True,timeout=60)
            need(r.returncode!=0 and not r.stdout,'expected rejection '+label);rejected.append(label)
    print(json.dumps(dict(profile='ALAC32 mono decode only',candidate=opt.candidate_sha,ffmpeg=opt.ffmpeg_sha,ffprobe=opt.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
