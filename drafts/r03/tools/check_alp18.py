#!/usr/bin/env python3
"""Independent pinned FFmpeg IMA ALP codec decode and encode reconstruction."""
import argparse,json,math,random,struct
from pathlib import Path
from check_pcm_wire13 import digest,run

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
    cases=[];rate=22050;n=512
    for ch in [1,2]:
        for pattern in ['tone','ramp','silence','noise']:
            rng=random.Random(631);values=[]
            for i in range(n):
                for lane in range(ch):
                    if pattern=='tone':v=round(12000*math.sin(2*math.pi*(341+lane*137)*i/rate))
                    elif pattern=='ramp':v=(i*111+lane*371)%40000-20000
                    elif pattern=='silence':v=0
                    else:v=rng.randint(-25000,25000)
                    values.append(v)
            raw=struct.pack('<%dh'%len(values),*values)
            ref=run([ff,'-v','error','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:','-c:a','adpcm_ima_alp','-f','alp','-type','pcm','pipe:1'],raw)
            meta=json.loads(run([fp,'-v','error','-f','alp','-show_packets','-show_streams','-of','json','pipe:0'],ref))
            stream=meta['streams'][0];packet,=meta['packets'];pos,size=int(packet['pos']),int(packet['size'])
            if stream['codec_name']!='adpcm_ima_alp' or stream['channels']!=ch or size!=n*ch//2:raise ValueError('wrong ALP descriptor')
            expected=run([ff,'-v','error','-f','alp','-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:1'],ref)
            decoded=run([fm,'decode','adpcm_ima_alp',rate,ch],ref[pos:pos+size])
            native=run([fm,'encode','adpcm_ima_alp',rate,ch],raw)
            cross=run([ff,'-v','error','-f','alp','-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:1'],ref[:pos]+native+ref[pos+size:])
            if decoded!=expected or cross!=run([fm,'decode','adpcm_ima_alp',rate,ch],native) or len(cross)!=len(raw):raise ValueError('ALP exact reconstruction mismatch')
            # Exhaustive byte patterns exercise both lane layouts and code signs.
            codes=bytes(range(256))*(size//256)
            oracle=run([ff,'-v','error','-f','alp','-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:1'],ref[:pos]+codes+ref[pos+size:])
            if oracle!=run([fm,'decode','adpcm_ima_alp',rate,ch],codes):raise ValueError('ALP octet decode mismatch')
            def rmse(b):
                r=struct.unpack('<%dh'%len(values),b)
                return math.sqrt(sum((x-y)**2 for x,y in zip(values,r))/len(r))
            nr,rr=rmse(cross),rmse(expected)
            if nr>rr*1.15+1:raise ValueError(f'native quantizer error {nr} > reference {rr}')
            cases.append(dict(channels=ch,pattern=pattern,frames=n,ref_pcm_sha=digest(expected),native_pcm_sha=digest(cross),all_codes_pcm_sha=digest(oracle),native_rmse=nr,reference_rmse=rr))
    print(json.dumps(dict(profile='IMA ALP mono/stereo grouped octets and persistent predictor; no ALP mux',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases),indent=2))
if __name__=='__main__':main()
