#!/usr/bin/env python3
"""Bidirectional native FLAC independent surround assignments against pinned FFmpeg 9.1."""
import argparse,hashlib,json,random,struct,subprocess,tempfile
from pathlib import Path
from check_wave03 import run,hexdump,sha,need

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+name,required=True,type=Path)
        p.add_argument('--'+name+'-sha',required=True)
    a=p.parse_args()
    fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
    for b,n in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
        need(sha(b.read_bytes())==getattr(a,n+'_sha'),'pin mismatch: '+n)
        if b!=fm:need(run([b,'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference')
    cases=[];neg=[]
    def reject(name,args,data):
        r=subprocess.run(list(map(str,args)),input=data,capture_output=True,timeout=35)
        need(r.returncode!=0 and not r.stdout,'accepted '+name);neg.append(name)
    with tempfile.TemporaryDirectory() as td:
        root=Path(td)
        for width in (16,24,32):
            fmt='s%dle'%width; action='flac'+('' if width==16 else str(width));lane=width//8
            for ch,layout in [(3,'3.0'),(4,'quad'),(5,'5.0'),(6,'5.1'),(7,'6.1'),(8,'7.1')]:
                for pattern in ('noise','markers','constant'):
                    n=769;rate=48000;rng=random.Random(70138+ch+width);raw=bytearray()
                    for i in range(n):
                        for c in range(ch):
                            if pattern=='noise':v=rng.getrandbits(width)
                            elif pattern=='markers':v=(1<<(width-1))+(c<<8)+i if i%31==c else i*(c+1)
                            else:v=13+(2**(width-1)-25)*((c+1)%3)
                            raw.extend((v%2**width).to_bytes(lane,'little'))
                    native=run([fm,action+'-encode',rate,ch,0],raw)
                    need(native[3]>>4==ch-1,'noncanonical channel assignment')
                    packed=(rate<<44)|((ch-1)<<41)|((width-1)<<36)|n
                    meta=struct.pack('>HH',n,n)+len(native).to_bytes(3,'big')*2+packed.to_bytes(8,'big')+hashlib.md5(raw).digest()
                    nf=root/'native.flac';nf.write_bytes(b'fLaC\x80\x00\x00\x22'+meta+native)
                    cross=run([ff,'-v','error','-i',nf,'-c:a','pcm_'+fmt,'-f',fmt,'pipe:1'])
                    need(cross==raw,'oracle reading native failed')
                    ref=root/'ref.flac'
                    run([ff,'-y','-v','error','-f',fmt,'-ar',rate,'-channel_layout',layout,'-i','pipe:','-c:a','flac','-strict','experimental','-bits_per_raw_sample',width,'-frame_size',256,ref],raw)
                    info=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_data','-of','json',ref]))
                    need(int(info['streams'][0]['bits_per_raw_sample'])==width,'wrong reference width')
                    decoded=bytearray();t=0
                    for packet in info['packets']:
                        count=int(packet['duration'])
                        need(int(packet['pts'])==t,'unexpected reference clock')
                        decoded.extend(run([fm,action+'-decode',rate,ch,count,t],hexdump(packet['data'])))
                        t+=count
                    need(decoded==raw and t==n,'native reading reference failed')
                    cases.append(dict(width=width,channels=ch,layout=layout,pattern=pattern,frames=n,packets=len(info['packets']),pcm_sha=sha(raw)))
                    if pattern=='markers':
                        reject(f'{width}_{ch}_wrong_channels',[fm,action+'-decode',rate,ch-1,n,0],native)
                        reject(f'{width}_{ch}_partial_lane',[fm,action+'-encode',rate,ch,0],raw[:-1])
    print(json.dumps(dict(profile='canonical FLAC 3..8 scalar independent channels, frame only',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=neg),indent=2))
if __name__=='__main__':main()
