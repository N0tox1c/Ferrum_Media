#!/usr/bin/env python3
"""Native FLAC width-32 frames compared with pinned FFmpeg 9.1."""
import argparse,hashlib,json,math,random,struct,tempfile
from pathlib import Path
from check_wave03 import run,hexdump,sha,need

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+name,required=True,type=Path)
        p.add_argument('--'+name+'-sha',required=True)
    a=p.parse_args()
    fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
    for bin,name in [(fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')]:
        need(sha(bin.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
    for bin,name in [(ff,'ffmpeg'),(fp,'ffprobe')]:
        need(run([bin,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
    cases=[]
    with tempfile.TemporaryDirectory() as td:
        root=Path(td)
        for ch in [1,2]:
            for pattern,frames in [('edges',257),('smooth',2048),('noise',4096),('constant',1024)]:
                rate=48000
                rng=random.Random(709121)
                values=[]
                for i in range(frames):
                    for c in range(ch):
                        if pattern=='edges':v=[-2147483648,2147483647,-1,0,1,123456789,-1765432109][(i+2*c)%7]
                        elif pattern=='smooth':v=round(1700000000*math.sin(0.031*i+c*0.05)+200000000*math.cos(0.055*i))
                        elif pattern=='noise':v=rng.randint(-2147483648,2147483647)
                        else:v=-123456+c*987654
                        values.append(v)
                raw=b''.join((v&0xffffffff).to_bytes(4,'little') for v in values)
                native=run([fm,'flac32-encode',rate,ch,0],raw)
                packed=(rate<<44)|((ch-1)<<41)|(31<<36)|frames
                meta=struct.pack('>HH',frames,frames)+len(native).to_bytes(3,'big')*2+packed.to_bytes(8,'big')+hashlib.md5(raw).digest()
                nf=root/'native.flac';nf.write_bytes(b'fLaC\x80\x00\x00\x22'+meta+native)
                cross=run([ff,'-v','error','-i',nf,'-c:a','pcm_s32le','-f','s32le','pipe:1'])
                need(cross==raw,'FFmpeg reading native FLAC32 failed')
                ref=root/'ref.flac'
                run([ff,'-y','-v','error','-f','s32le','-ar',rate,'-ac',ch,'-i','pipe:','-c:a','flac','-strict','experimental','-bits_per_raw_sample',32,'-compression_level',8,'-frame_size',1024 if frames>=1024 else frames,ref],raw)
                info=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_data','-of','json',ref]))
                need(info['streams'][0]['bits_per_raw_sample']=='32','reference does not contain 32-bit audio')
                pos=0;decoded=bytearray()
                for packet in info['packets']:
                    n=int(packet['duration']);t=int(packet['pts'])
                    need(t==pos and 0<n<=4096,'FLAC packet timing')
                    decoded.extend(run([fm,'flac32-decode',rate,ch,n,t],hexdump(packet['data'])))
                    pos+=n
                need(pos==frames and decoded==raw,'native decoding reference FLAC32 failed')
                cases.append(dict(channels=ch,pattern=pattern,frames=frames,packets=len(info['packets']),native_frame_bytes=len(native),raw_sha=sha(raw)))
    print(json.dumps(dict(profile='FLAC native PCM32 mono/stereo; no container claim',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases),indent=2))
if __name__=='__main__':main()
