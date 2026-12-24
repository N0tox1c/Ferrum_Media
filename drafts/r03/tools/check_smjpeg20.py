#!/usr/bin/env python3
"""Independent authored SMJPEG APCM wrapper with pinned FFmpeg 9.1 decode."""
import argparse,json,struct
from pathlib import Path
from check_pcm_wire13 import digest,run
from check_wave03 import hexdump

def wrap(packet,rate):
    # Minimal legal header and single timestamped sndD packet. Wrapper bytes
    # are not produced by or part of the native elementary codec.
    return (b'\0\x0aSMJPEG'+bytes(8)+b'_SND'+struct.pack('>I',8)+
            struct.pack('>HBB4s',rate,4,1,b'APCM')+
            b'HENDsndD'+struct.pack('>II',0,len(packet))+packet+b'DONE')

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
    a=p.parse_args()
    fm,ff,fp=[getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe')]
    for path,name in [(fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')]:
        if digest(path.read_bytes())!=getattr(a,name+'_sha'):raise ValueError('binary pin mismatch')
    for exe,name in [(ff,'ffmpeg'),(fp,'ffprobe')]:
        if not run([exe,'-version']).startswith(f'{name} version 9.1 '.encode()):raise ValueError('wrong oracle')
    cases=[]
    for rate in [8000,22050,44100]:
        for predictor,index,raw in [(0,0,bytes(range(256))),(-32768,88,b'\xff'*19),(32767,88,b'\x77'*19),(-15679,40,bytes((i*73+17)%256 for i in range(127)))]:
            packet=struct.pack('>hBB',predictor,index,0)+raw
            container=wrap(packet,rate)
            meta=json.loads(run([fp,'-v','error','-f','smjpeg','-show_packets','-show_streams','-show_data','-of','json','pipe:'],container))
            stream=meta['streams'][0];q,=meta['packets'];pos,size=int(q['pos']),int(q['size'])
            if stream['codec_name']!='adpcm_ima_smjpeg' or stream['channels']!=1 or int(stream['sample_rate'])!=rate or size!=len(packet) or hexdump(q["data"])!=packet:raise ValueError('unexpected SMJPEG stream')
            expected=run([ff,'-v','error','-f','smjpeg','-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:'],container)
            actual=run([fm,'decode','adpcm_ima_smjpeg',rate,1],packet)
            if actual!=expected or len(actual)!=len(raw)*4:raise ValueError('SMJPEG reference mismatch')
            cases.append(dict(rate=rate,predictor=predictor,index=index,frames=len(raw)*2,pcm_sha=digest(actual)))
    print(json.dumps(dict(profile='IMA SMJPEG mono independent packets; no SMJPEG mux',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases),indent=2))
if __name__=='__main__':main()
