#!/usr/bin/env python3
"""Independent WAV tag 0x0010 Dialogic OKI decoding; no container claim."""
import argparse,json,struct
from pathlib import Path
from check_pcm_wire13 import digest,run
from check_wave03 import hexdump

def wrap(packet,rate,ch):
    fmt=struct.pack('<HHIIHHH',0x10,ch,rate,rate*ch//2,len(packet),4,0)
    def chunk(tag,body):return tag+struct.pack('<I',len(body))+body+(b'\0' if len(body)%2 else b'')
    data=b'WAVE'+chunk(b'fmt ',fmt)+chunk(b'data',packet)
    return b'RIFF'+struct.pack('<I',len(data))+data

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
    for ch in [1,2]:
        for rate in [8000,16000]:
            for pattern,packet in [('octets',bytes(range(256))),('positive',b'\x77'*128),('negative',b'\xff'*128),('vary',bytes((i*73+17)%256 for i in range(127)))]:
                container=wrap(packet,rate,ch)
                meta=json.loads(run([fp,'-v','error','-f','wav','-show_packets','-show_streams','-show_data','-of','json','pipe:'],container))
                stream=meta['streams'][0];q,=meta['packets']
                if stream['codec_name']!='adpcm_ima_oki' or stream['channels']!=ch or int(stream['sample_rate'])!=rate or hexdump(q['data'])!=packet:raise ValueError('unexpected OKI stream')
                expected=run([ff,'-v','error','-f','wav','-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:'],container)
                actual=run([fm,'decode','adpcm_ima_oki',rate,ch],packet)
                if actual!=expected or len(actual)!=len(packet)*4:raise ValueError('OKI reference mismatch')
                cases.append(dict(rate=rate,channels=ch,pattern=pattern,frames=len(packet)*2//ch,pcm_sha=digest(actual)))
    print(json.dumps(dict(profile='Dialogic OKI headerless persistent 12-bit predictor, S16LE output; no WAV mux',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases),indent=2))
if __name__=='__main__':main()
