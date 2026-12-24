#!/usr/bin/env python3
"""Authored bounded ALAC PCM32 canonical SCE / shifted CPE decode vs FFmpeg 9.1."""
import argparse,json,struct,tempfile,random,subprocess
from pathlib import Path
from check_wave06 import run,sha,need,caf_alac,hexdump
from check_alac32_24 import cookie
MAP={2:((0,(0,1)),),3:((0,(2,)),(0,(0,1))),4:((0,(2,)),(0,(0,1)),(1,(3,))),5:((0,(2,)),(0,(0,1)),(1,(3,4))),6:((0,(2,)),(0,(0,1)),(1,(4,5)),(1,(3,))),7:((0,(2,)),(0,(0,1)),(1,(4,5)),(1,(6,)),(2,(3,)))}
def packet(samples,frames,ch,shift,order,raw_sce=False,invalid=None):
    n=len(samples)//ch;b=''
    for i,(tag,lanes) in enumerate(MAP[ch]):
        k=len(lanes);raw=(raw_sce and k==1) or invalid=='escape-cpe' and k==2
        sh=0 if raw or invalid=='unshifted-cpe' and k==2 else shift
        b+=f'{k-1:03b}{tag^(1 if i==0 and invalid=="instance" else 0):04b}'+'0'*12+str(int(n!=frames))+f'{sh//8:02b}'+str(int(raw))
        if n!=frames:b+=f'{n:032b}'
        vals=[samples[t*ch+lane] for t in range(n) for lane in lanes]
        if raw:b+=''.join(f'{v&0xffffffff:032b}' for v in vals);continue
        b+=('0000000000000001' if invalid=='weighted-cpe' and k==2 else '0'*16)+('0000'+'0110'+'000'+f'{order:05b}'+'0'*(16*order))*k
        if sh:b+=''.join(f'{v&((1<<sh)-1):0{sh}b}' for v in vals)
        w=32-sh+k-1
        for lane in range(k):
            last=0
            for v in vals[lane::k]:
                v>>=sh;e=(v-last)&((1<<w)-1);last=v if order==31 else 0
                e=(e^(1<<(w-1)))-(1<<(w-1));e=(e<<1)^(e>>(w-1))
                b+='1'*9+f'{e:0{w}b}'
    b+='111';b+='0'*(-len(b)%8);return int(b,2).to_bytes(len(b)//8,'big')
def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+n,required=True,type=Path);p.add_argument('--'+n+'-sha',required=True)
    a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
    for b,n in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
        need(sha(b.read_bytes())==getattr(a,n+'_sha'),'pin mismatch')
        if n!='candidate':need(run([b,'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference')
    cases=[];rejected=[]
    with tempfile.TemporaryDirectory() as td:
        carrier=Path(td)/'sample.caf'
        for ch in MAP:
            for rate in (8000,48000):
                for sh,order,raw_sce in ((8,0,False),(8,31,True),(16,0,True),(16,31,False)):
                    for n,frames in ((64,64),(171,256)):
                        r=random.Random(1376+n+ch);s=[-2**31,2**31-1,-1,0,1]+[r.randint(-2**31,2**31-1) for _ in range(n*ch-5)]
                        cfg=cookie(frames,rate,ch);q=packet(s,frames,ch,sh,order,raw_sce)
                        raw=struct.pack('<'+'i'*len(s),*s);carrier.write_bytes(caf_alac(cfg,[q],n))
                        info=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_data','-of','json',carrier]))
                        need(info['streams'][0]['bits_per_raw_sample']=='32' and len(info['packets'])==1 and hexdump(info['packets'][0]['data'])==q,'carrier mismatch')
                        expected=run([ff,'-v','error','-i',carrier,'-c:a','pcm_s32le','-f','s32le','pipe:'])
                        actual=run([fm,'alac-decode',rate,ch,n,-7],struct.pack('>I',len(cfg))+cfg+q)
                        need(expected==actual==raw,f'PCM32 mismatch {ch=} {rate=} {sh=} {order=} {raw_sce=} {n=}')
                        cases.append(dict(channels=ch,rate=rate,shift=sh,order=order,raw_sce=raw_sce,frames=n,configured_frames=frames,pcm_sha256=sha(raw)))
            n=64;s=list(range(n*ch));cfg=cookie(n,48000,ch);q=packet(s,n,ch,8,0)
            for label,payload,count in [('escape-cpe',packet(s,n,ch,8,0,invalid='escape-cpe'),n),('unshifted-cpe',packet(s,n,ch,8,0,invalid='unshifted-cpe'),n),('weighted-cpe',packet(s,n,ch,8,0,invalid='weighted-cpe'),n),('instance',packet(s,n,ch,8,0,invalid='instance'),n),('truncated',q[:-1],n),('trailing',q+b'\0',n),('wrong-duration',q,n-1)]:
                r=subprocess.run([fm,'alac-decode','48000',str(ch),str(count),'0'],input=struct.pack('>I',len(cfg))+cfg+payload,capture_output=True,timeout=60)
                need(r.returncode!=0 and not r.stdout,'expected rejection '+label);rejected.append([ch,label])
    print(json.dumps(dict(profile='ALAC32 canonical 2-7 channel decode, compressed shifted CPE only',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
