#!/usr/bin/env python3
"""Anchored IMA Acorn and 4XM elementary mono/stereo; no container support."""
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
    for codec in ('adpcm_4xm','adpcm_ima_acorn'):
        for ch in (1,2):
            for rate in (8000,44100):
                for pred,idx,data in ((0,0,bytes(range(256))),(-32768,88,b'\xff'*60),(32767,88,b'\x77'*60),(-12345,51,bytes((i*73+19)%256 for i in range(120)))):
                    predictors=[pred,10003][:ch];indices=[idx,31][:ch]
                    if codec=='adpcm_4xm':header=struct.pack('<'+'h'*ch,*predictors)+struct.pack('<'+'H'*ch,*indices)
                    else:header=b''.join(struct.pack('<hH',p,i) for p,i in zip(predictors,indices))
                    pkt=header+data
                    layout='mono' if ch==1 else 'stereo'
                    info=json.loads(run([fp,'-v','error','-f','s16le','-sample_rate',str(rate),'-ch_layout',layout,'-show_packets','-show_entries','packet=size','-of','json','pipe:'],pkt))
                    if [int(v['size']) for v in info['packets']]!=[len(pkt)]:raise ValueError('input split unexpectedly')
                    expected=run([ff,'-v','error','-f','s16le','-ar',rate,'-ac',ch,'-c:a',codec,'-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:'],pkt)
                    actual=run([fm,'decode',codec,rate,ch],pkt)
                    if actual!=expected or len(actual)!=4*len(data):raise ValueError(f'{codec} bit exact mismatch {ch=} {rate=} {pred=} {idx=}')
                    cases.append(dict(codec=codec,channels=ch,rate=rate,predictor=pred,index=idx,frames=2*len(data)//ch,pcm_sha256=digest(actual)))
        for label,ch,pkt in [('invalid_index',1,bytes([0,0,89,0,9,0])),('high_index_byte',1,bytes([0,0,0,1,7,0])),('no_nibbles',1,bytes(4)),('packet_cap',1,bytes(4098)),('incomplete_stereo',2,bytes(8)),('odd_stereo_payload',2,bytes(9))]:
            r=subprocess.run([fm,'decode',codec,'8000',str(ch)],input=pkt,capture_output=True,timeout=30)
            if not r.returncode or r.stdout:raise ValueError('expected rejection: '+codec+' '+label)
            rejected.append(codec+':'+label)
    print(json.dumps(dict(profile='elementary 4XM and Acorn mono/stereo',candidate=opt.candidate_sha,ffmpeg=opt.ffmpeg_sha,ffprobe=opt.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
