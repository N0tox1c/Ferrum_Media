#!/usr/bin/env python3
"""WavPack mono/stereo PCM16 lossless standalone blocks vs pinned FFmpeg9.1."""
import argparse,struct,random,json,subprocess,tempfile
from pathlib import Path
from check_pcm_wire13 import digest,run

def blocks(data):
    p=0;rows=[]
    while data[p:p+4]==b'wvpk':
        size=int.from_bytes(data[p+4:p+8],'little')+8
        if size<32 or p+size>len(data):raise ValueError('bad WavPack block extent')
        q=data[p:p+size];n=int.from_bytes(q[20:24],'little')
        if n:rows.append((n,q))
        p+=size
    if not rows:raise ValueError('no WavPack audio blocks')
    return rows
def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','ffprobe'):
        parser.add_argument('--'+name,required=True,type=Path);parser.add_argument('--'+name+'-sha',required=True)
    opt=parser.parse_args();fm,ff,fp=(getattr(opt,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
    for b,n in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
        if digest(b.read_bytes())!=getattr(opt,n+'_sha'):raise ValueError(n+' binary pin')
        if n!='candidate' and not run([b,'-version']).startswith((n+' version 9.1 ').encode()):raise ValueError(n+' version')
    cases=[];rejected=[]
    with tempfile.TemporaryDirectory() as td:
        ref=Path(td)/'ref.wv';native=Path(td)/'native.wv'
        for rate in (6000,8000,9600,11025,12000,16000,22050,24000,32000,44100,48000,64000,88200,96000,192000):
            for ch in (1,2):
                for label in ('silence','extrema','random','ramp','identical'):
                    n=4255;rng=random.Random(1376+ch)
                    pcm=[]
                    for i in range(n):
                        for c in range(ch):
                            if label=='silence':v=0
                            elif label=='extrema':v=(-32768,32767,0,-1)[(i+c)%4]
                            elif label=='random':v=rng.randrange(-32768,32768)
                            elif label=='ramp':v=(i*17+c*321)%65536-32768
                            else:v=(i*13)%10000-5000
                            pcm.append(v)
                    raw=struct.pack('<'+'h'*(n*ch),*pcm)
                    run([ff,'-v','error','-y','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:','-c:a','wavpack',
                        '-optimize_mono','1','-frame_size','2048',ref],raw)
                    stream=json.loads(run([fp,'-v','error','-show_streams','-of','json',ref]))['streams'][0]
                    if stream['codec_name']!='wavpack' or stream['sample_fmt']!='s16p' or int(stream['sample_rate'])!=rate or stream['channels']!=ch:raise ValueError('bad reference stream')
                    pos=0;flags=[];native_bytes=[]
                    for frames,q in blocks(ref.read_bytes()):
                        src=raw[pos*ch*2:(pos+frames)*ch*2]
                        flags.append(int.from_bytes(q[24:28],'little'))
                        decoded=run([fm,'wavpack-decode',rate,ch,pos-17],q)
                        if decoded!=src:raise ValueError(f'WavPack decode mismatch {rate=} {ch=} {label=} {flags[-1]:08x}')
                        actual=run([fm,'wavpack-encode',rate,ch,pos-17],src);rows=blocks(actual)
                        if len(rows)!=1 or rows[0][0]!=frames:raise ValueError('native encoder block extent')
                        native.write_bytes(actual)
                        cross=run([ff,'-v','error','-i',native,'-c:a','pcm_s16le','-f','s16le','pipe:'])
                        if cross!=src:raise ValueError(f'WavPack encode mismatch {rate=} {ch=} {label=}')
                        native_bytes.append(len(actual));pos+=frames
                    if pos!=n:raise ValueError('missing source samples')
                    cases.append(dict(rate=rate,channels=ch,pattern=label,frames=n,blocks=len(flags),flags=flags,native_bytes=native_bytes,pcm_sha256=digest(raw)))
        q=blocks(native.read_bytes())[0][1]
        corrupt=bytearray(q);corrupt[28]^=1
        for label,action,rate,ch,data in [('crc','wavpack-decode',192000,2,corrupt),('truncated','wavpack-decode',192000,2,q[:-1]),
          ('trailing','wavpack-decode',192000,2,q+b'\0'),('wrong_channels','wavpack-decode',192000,1,q),('wrong_rate','wavpack-decode',8000,2,q),
          ('odd_pcm','wavpack-encode',192000,2,b'\0\1'),('unsupported_rate','wavpack-encode',12345,1,b'\0\1'),
          ('oversize','wavpack-encode',192000,1,bytes(2*32769))]:
            r=subprocess.run([fm,action,str(rate),str(ch),'0'],input=data,capture_output=True,timeout=60)
            if not r.returncode or r.stdout:raise ValueError('expected rejection '+label)
            rejected.append(label)
    print(json.dumps(dict(profile='WavPack v4 lossless PCM16 mono/stereo standalone blocks, CRC checked; no container claim',
        candidate=opt.candidate_sha,ffmpeg=opt.ffmpeg_sha,ffprobe=opt.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
