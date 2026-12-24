#!/usr/bin/env python3
"""Elementary mono Funcom IMA ISS packets versus pinned native FFmpeg; no ISS container claim."""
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
    cases=[];codec='adpcm_ima_iss'
    for rate in (8000,44100):
        for pred,index,raw in ((0,0,bytes(range(256))),(-32768,88,b'\xff'*60),(32767,88,b'\x77'*60),(-12345,51,bytes((i*73+19)%256 for i in range(120)))):
            pkt=struct.pack('<hH',pred,index)+raw
            # A PCM demuxer is only a single packet feeder; force the ISS decoder.
            args=['-f','s16le','-ar',str(rate),'-ac','1']
            info=json.loads(run([fp,'-v','error','-f','s16le','-sample_rate',str(rate),'-ch_layout','mono','-show_packets','-show_entries','packet=size','-of','json','pipe:'],pkt))
            if [int(v['size']) for v in info['packets']]!=[len(pkt)]:raise ValueError('input split unexpectedly')
            expected=run([ff,'-v','error',*args,'-c:a',codec,'-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:'],pkt)
            actual=run([fm,'decode',codec,rate,1],pkt)
            if actual!=expected or len(actual)!=4*len(raw):raise ValueError('ISS bit-exact mismatch')
            cases.append(dict(rate=rate,predictor=pred,index=index,frames=2*len(raw),pcm_sha256=digest(actual)))
    rejected=[]
    for label,channels,pkt in [('invalid_index',1,bytes([0,0,89,0,9])),('high_index_byte',1,bytes([0,0,0,1,7])),('no_nibbles',1,bytes(4)),('stereo',2,bytes(8)),('packet_cap',1,bytes(4097))]:
        r=subprocess.run([fm,'decode',codec,'8000',str(channels)],input=pkt,capture_output=True,timeout=30)
        if not r.returncode or r.stdout:raise ValueError('expected rejection: '+label)
        rejected.append(label)
    print(json.dumps(dict(profile='elementary ISS mono decode only',candidate=opt.candidate_sha,ffmpeg=opt.ffmpeg_sha,ffprobe=opt.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
