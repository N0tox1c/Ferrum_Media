#!/usr/bin/env python3
"""ALAC canonical 7.1(wide) eight channels, precise lane order vs FFmpeg9.1."""
import argparse,json,math,random,struct,tempfile,subprocess
from pathlib import Path
from check_wave06 import run,sha,need,hexdump,caf_alac
from check_alac32_24 import cookie
from check_alac32_surround37 import MAP,packet
WIDE=((0,(2,)),(0,(6,7)),(1,(0,1)),(2,(4,5)),(1,(3,)))
MAP[8]=WIDE

def verify_escape(payload,source,n,bits):
    text=''.join(f'{v:08b}'for v in payload);pos=0
    def get(width):
        nonlocal pos
        q=int(text[pos:pos+width],2);pos+=width;return q
    for tag,lanes in WIDE:
        k=len(lanes);assert get(3)==k-1 and get(4)==tag and get(12)==0
        partial=get(1);assert get(2)==0 and get(1)==1 and partial==1 and get(32)==n
        for i in range(n):
            for lane in lanes:
                x=get(bits);x=(x^(1<<(bits-1)))-(1<<(bits-1));assert x==source[i*8+lane]
    assert get(3)==7 and all(c=='0' for c in text[pos:])

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for key in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+key,type=Path,required=True);p.add_argument('--'+key+'-sha',required=True)
    o=p.parse_args();fm,ff,fp=(getattr(o,k).resolve() for k in ('candidate','ffmpeg','ffprobe'))
    for k,b in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]:
        assert sha(b.read_bytes())==getattr(o,k+'_sha')
        if k!='candidate':assert run([b,'-version']).startswith((k+' version 9.1 ').encode())
    cases=[];rejected=[]
    def reject(label,args,data):
        z=subprocess.run(list(map(str,args)),input=data,capture_output=True,timeout=60);assert z.returncode and not z.stdout,label;rejected.append(label)
    with tempfile.TemporaryDirectory() as td:
        root=Path(td);ref=root/'ref.m4a';carrier=root/'native.caf';ch=8
        for rate in (44100,48000):
            for bits in (16,24):
                lane=bits//8;hi=(1<<(bits-1))-1;lo=-hi-1
                for pat in ('smooth','noise','constant','escape'):
                    n=64 if pat=='escape' else 4255;rng=random.Random(50+rate+bits);vals=[]
                    for i in range(n):
                        for c in range(ch):
                            if pat=='smooth':v=round(hi*.70*math.sin(0.031*i+c*.071)+hi*.04*math.cos(.055*i))
                            elif pat=='constant':v=lo//2+c*hi//9
                            else:v=rng.randint(lo,hi)
                            vals.append(v)
                    if pat in ('noise','escape'):vals[:4]=[lo,hi,-1,1]
                    raw=b''.join(v.to_bytes(lane,'little',signed=True)for v in vals);fmt=f's{bits}le'
                    cmd=[ff,'-v','error','-y','-f',fmt,'-ar',rate,'-channel_layout','7.1(wide)','-i','pipe:','-c:a','alac','-bits_per_raw_sample',bits]
                    run(cmd+[ref],raw)
                    info=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_data','-of','json',ref]));stream=info['streams'][0];assert stream['channel_layout']=='7.1(wide)' and int(stream['channels'])==8
                    cfg=hexdump(stream['extradata']);assert cfg[-19]==bits;cfg=cfg[:-12]+bytes(4)+cfg[-8:];pre=struct.pack('>I',len(cfg))+cfg;pos=0;decoded=bytearray();native=[]
                    for row in info['packets']:
                        count=int(row['duration']);assert int(row['pts'])==pos;wire=hexdump(row['data']);
                        if pat=='escape':verify_escape(wire,vals,n,bits)
                        decoded.extend(run([fm,'alac-decode',rate,ch,count,pos],pre+wire));encoded=run([fm,'alac-encode',rate,ch,pos],pre+raw[pos*ch*lane:(pos+count)*ch*lane]);native.append(encoded);pos+=count
                    assert pos==n and decoded==raw,(rate,bits,pat,'D');carrier.write_bytes(caf_alac(cfg,native,n));cross=run([ff,'-v','error','-i',carrier,'-f',fmt,'-c:a','pcm_'+fmt,'pipe:']);assert cross==raw,(rate,bits,pat,'E')
                    native_info=json.loads(run([fp,'-v','error','-show_streams','-of','json',carrier]));assert native_info['streams'][0]['channel_layout']=='7.1(wide)'
                    if pat=='constant':assert sum(map(len,native))<len(raw)//4
                    cases.append(dict(direction='D/E',rate=rate,bits=bits,pattern=pat,frames=n,packets=len(native),sha=sha(raw)))
                    if pat=='escape':
                        reject([rate,bits,'wrong channels'],[fm,'alac-decode',rate,7,n,0],pre+wire)
                        reject([rate,bits,'wrong duration'],[fm,'alac-decode',rate,8,n-1,0],pre+wire)
                        reject([rate,bits,'wrong instance'],[fm,'alac-decode',rate,8,n,0],pre+bytes([wire[0]^2])+wire[1:])
                        reject([rate,bits,'trailing'],[fm,'alac-decode',rate,8,n,0],pre+wire+b'\0')
                        reject([rate,bits,'truncated'],[fm,'alac-decode',rate,8,n,0],pre+wire[:-1])
                        reject([rate,bits,'partial PCM'],[fm,'alac-encode',rate,8,0],pre+raw[:-1])
            for shift,order,raw_sce in ((8,0,False),(8,31,True),(16,0,True),(16,31,False)):
                for n,frames in ((64,64),(171,256)):
                    rng=random.Random(50+n+rate);vals=[-2**31,2**31-1,-1,0,1]+[rng.randint(-2**31,2**31-1)for _ in range(n*8-5)];raw=struct.pack('<'+'i'*len(vals),*vals);cfg=cookie(frames,rate,8);pre=struct.pack('>I',len(cfg))+cfg;q=packet(vals,frames,8,shift,order,raw_sce);carrier.write_bytes(caf_alac(cfg,[q],n))
                    info=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_data','-of','json',carrier]));assert info['streams'][0]['channel_layout']=='7.1(wide)' and info['streams'][0]['bits_per_raw_sample']=='32' and len(info['packets'])==1 and hexdump(info['packets'][0]['data'])==q
                    truth=run([ff,'-v','error','-i',carrier,'-c:a','pcm_s32le','-f','s32le','pipe:']);actual=run([fm,'alac-decode',rate,8,n,-7],pre+q);assert actual==truth==raw,(rate,shift,order,raw_sce,n)
                    cases.append(dict(direction='D',rate=rate,bits=32,shift=shift,order=order,raw_sce=raw_sce,frames=n,packets=1,sha=sha(raw)))
            n=64;vals=list(range(n*8));cfg=cookie(n,rate,8);pre=struct.pack('>I',len(cfg))+cfg;q=packet(vals,n,8,8,0)
            for label,payload in [('escape-cpe',packet(vals,n,8,8,0,invalid='escape-cpe')),('unshifted-cpe',packet(vals,n,8,8,0,invalid='unshifted-cpe')),('weighted-cpe',packet(vals,n,8,8,0,invalid='weighted-cpe')),('instance',packet(vals,n,8,8,0,invalid='instance')),('truncated',q[:-1]),('trailing',q+b'\0')]:reject([rate,32,label],[fm,'alac-decode',rate,8,n,0],pre+payload)
            reject([rate,32,'encode unsupported'],[fm,'alac-encode',rate,8,0],pre+struct.pack('<'+'i'*len(vals),*vals))
    print(json.dumps(dict(profile='ALAC canonical 7.1(wide) 16/24 D/E; 32 shifted CPE D',cases=cases,rejected=rejected,candidate=o.candidate_sha,ffmpeg=o.ffmpeg_sha,ffprobe=o.ffprobe_sha),indent=2))
if __name__=='__main__':main()
