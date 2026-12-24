#!/usr/bin/env python3
"""WavPack PCM24 lossless standalone blocks and canonical member sets vs pinned FFmpeg9.1."""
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
        for rate in (44100,48000):
            for ch,layout in [(1,'mono'),(2,'stereo'),(3,'3.0'),(4,'quad'),(5,'5.0'),(6,'5.1')]:
                n=993;raw=b''.join((((i*(j+11)*8197+j*191+random.Random(i*17+j).randrange(65535))%16777216)-8388608).to_bytes(3,'little',signed=True) for i in range(n) for j in range(ch))
                run([ff,'-v','error','-y','-f','s24le','-ar',rate,'-channel_layout',layout,'-i','pipe:','-c:a','wavpack','-bits_per_raw_sample','24',ref],raw)
                wire=b''.join(q for _,q in blocks(ref.read_bytes()))
                assert run([fm,'wavpack24-decode',rate,ch,-17],wire)==raw
                native.write_bytes(run([fm,'wavpack24-encode',rate,ch,-17],raw))
                stream=json.loads(run([fp,'-v','error','-show_streams','-of','json',native]))['streams'][0]
                assert stream['channel_layout']==layout and int(stream['sample_rate'])==rate
                assert run([ff,'-v','error','-i',native,'-f','s24le','pipe:'])==raw
                cases.append(dict(rate=rate,layout=layout,frames=n,sha=digest(raw)))
                for label,b in [('index_overflow',wire[:16]+bytes([255])*4+wire[20:]),('bad_total',wire[:12]+bytes([1,0,0,0])+wire[16:]),('truncated',wire[:-1]),('extra_set',wire+wire),('crc',wire[:28]+bytes([wire[28]^1])+wire[29:])]:
                    r=subprocess.run([fm,'wavpack24-decode',str(rate),str(ch),'0'],input=b,capture_output=True,timeout=60)
                    assert r.returncode and not r.stdout,(rate,layout,label);rejected.append([rate,layout,label])
    print(json.dumps(dict(cases=cases,rejected=rejected,candidate=opt.candidate_sha,ffmpeg=opt.ffmpeg_sha)))
if __name__=='__main__':main()
