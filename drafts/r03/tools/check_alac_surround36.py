#!/usr/bin/env python3
"""Native ALAC PCM24 frame bidirectional comparison with FFmpeg 9.1."""
import argparse,json,math,random,struct,tempfile
from pathlib import Path
from check_wave06 import run,sha,need,hexdump,caf_alac

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
    a=p.parse_args()
    fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
    for bin,name in [(fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')]:
        need(sha(bin.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
    for bin,name in [(ff,'ffmpeg'),(fp,'ffprobe')]:
        need(run([bin,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
    cases=[]
    with tempfile.TemporaryDirectory() as td:
        root=Path(td)
        for ch,layout in [(3,"3.0"),(4,"4.0"),(5,"5.0"),(6,"5.1"),(7,"6.1(back)")]:
            for bits in (16,24):
                for pattern in ('smooth','noise','constant'):
                    rate=48000;n=4255;rng=random.Random(99518)
                    vals=[]
                    for i in range(n):
                        for c in range(ch):
                            if pattern=='smooth':v=round(6500000*math.sin(0.031*i+c*0.05)+400000*math.cos(0.055*i))
                            elif pattern=='noise':v=rng.randint(-8388608,8388607)
                            else:v=-123456+c*987654
                            vals.append(v)
                    if pattern=='noise':vals[:4]=[-8388608,8388607,-1,1]
                    if bits==16:vals=[v>>8 for v in vals]
                    lane=bits//8;raw=b''.join((v&((1<<bits)-1)).to_bytes(lane,'little') for v in vals)
                    ref=root/'ref.m4a'
                    run([ff,'-y','-v','error','-f',f's{bits}le','-ar',rate,'-channel_layout',layout,'-i','pipe:','-c:a','alac','-bits_per_raw_sample',bits,ref],raw)
                    j=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_data','-of','json',ref]))
                    stream=j['streams'][0];cfg=hexdump(stream['extradata']);need(cfg[-19]==bits,'wrong ALAC cookie sample width')
                    cfg=cfg[:-12]+bytes(4)+cfg[-8:] # explicit unknown maxFrameBytes; retain hard cap
                    pre=struct.pack('>I',len(cfg))+cfg;pos=0;decoded=bytearray();native=[];low=[]
                    for packet in j['packets']:
                        frames=int(packet['duration']);t=int(packet['pts']);need(t==pos and frames>0,'ALAC packet timing')
                        coded=hexdump(packet['data']);low.append((coded[2]>>2)&3)
                        decoded.extend(run([fm,'alac-decode',rate,ch,frames,pos],pre+coded))
                        native.append(run([fm,'alac-encode',rate,ch,pos],pre+raw[pos*ch*lane:(pos+frames)*ch*lane]))
                        pos+=frames
                    need(pos==n and decoded==raw,'native decoding reference ALAC24 mismatch')
                    nf=root/'native.caf';nf.write_bytes(caf_alac(cfg,native,n))
                    cross=run([ff,'-v','error','-i',nf,'-c:a',f'pcm_s{bits}le','-f',f's{bits}le','pipe:1'])
                    need(cross==raw,'FFmpeg reading native ALAC24 mismatch')
                    if pattern=='constant':need(sum(map(len,native))<len(raw)//4,'constant ALAC24 should compress')
                    cases.append(dict(bits=bits,channels=ch,pattern=pattern,frames=n,packets=len(native),reference_shifted_bytes=low,native_packet_bytes=list(map(len,native)),raw_sha=sha(raw)))
    need(any(any(q>0 for q in c['reference_shifted_bytes']) for c in cases),'no shifted low-byte reference vector')
    print(json.dumps(dict(profile='ALAC native PCM24 3-7 channel; no container claim',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases),indent=2))
if __name__=='__main__':main()
