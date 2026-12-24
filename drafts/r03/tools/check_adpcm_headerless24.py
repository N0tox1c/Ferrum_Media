#!/usr/bin/env python3
"""Headerless SSI and zero-initialized APC elementary packets vs native FFmpeg."""
import argparse,json,struct,subprocess
from pathlib import Path
from check_pcm_wire13 import digest,run

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','ffprobe'):
        parser.add_argument('--'+name,required=True,type=Path);parser.add_argument('--'+name+'-sha',required=True)
    opt=parser.parse_args();fm,ff,fp=(getattr(opt,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
    for b,n in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
        if digest(b.read_bytes())!=getattr(opt,n+'_sha'):raise ValueError(n+' binary pin')
        if n!='candidate' and not run([b,'-version']).startswith((n+' version 9.1 ').encode()):raise ValueError(n+' version')
    cases=[];rejected=[]
    for codec in ('adpcm_ima_ssi','adpcm_ima_apc'):
        for ch in (1,2):
            for rate in (8000,44100):
                for label,pkt in [('octets',bytes(range(256))),('positive',b'\x77'*128),('negative',b'\xff'*128),
                    ('pattern',bytes((i*73+19)%256 for i in range(128))),('long',bytes(range(256))*4)]:
                    layout='mono' if ch==1 else 'stereo'
                    info=json.loads(run([fp,'-v','error','-f','s16le','-sample_rate',str(rate),'-ch_layout',layout,'-show_packets','-show_entries','packet=size','-of','json','pipe:'],pkt))
                    sizes=[int(v['size']) for v in info['packets']]
                    if sum(sizes)!=len(pkt):raise ValueError('raw feeder extent mismatch')
                    expected=run([ff,'-v','error','-f','s16le','-ar',rate,'-ac',ch,'-c:a',codec,'-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:'],pkt)
                    actual=run([fm,'decode',codec,rate,ch],pkt)
                    if actual!=expected or len(actual)!=4*len(pkt):raise ValueError(f'{codec} bit exact mismatch {ch=} {rate=} {label=}')
                    cases.append(dict(codec=codec,channels=ch,rate=rate,pattern=label,frames=2*len(pkt)//ch,reference_packets=sizes,pcm_sha256=digest(actual)))
        for label,ch,pkt in [('empty',1,b''),('packet_cap',1,bytes(1025)),('channels',3,bytes(16))]:
            r=subprocess.run([fm,'decode',codec,'8000',str(ch)],input=pkt,capture_output=True,timeout=30)
            if not r.returncode or r.stdout:raise ValueError('expected rejection: '+codec+' '+label)
            rejected.append(codec+':'+label)
    print(json.dumps(dict(profile='elementary SSI and zero-initialized APC mono/stereo; no container or extradata claim',candidate=opt.candidate_sha,ffmpeg=opt.ffmpeg_sha,ffprobe=opt.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
