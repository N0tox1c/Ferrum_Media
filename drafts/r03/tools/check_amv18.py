#!/usr/bin/env python3
"""Independent IMA AMV packet decode and mono encode crossread with FFmpeg 9.1."""
import argparse,json,math,random,struct,tempfile
from pathlib import Path
from check_pcm_wire13 import digest,run

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','ffprobe','fixture-generator'):
        p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
    a=p.parse_args()
    fm,ff,fp,gen=[getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe','fixture_generator')]
    for path,name in [(fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe'),(gen,'fixture_generator')]:
        if digest(path.read_bytes())!=getattr(a,name+'_sha'):raise ValueError('binary pin mismatch')
    for exe,name in [(ff,'ffmpeg'),(fp,'ffprobe')]:
        if not run([exe,'-version']).startswith(f'{name} version 9.1 '.encode()):raise ValueError('wrong oracle')
    cases=[];rate=22050;n=882;count=4
    with tempfile.TemporaryDirectory() as td:
        root=Path(td)
        for pattern in ['tone','ramp','silence','noise']:
            rng=random.Random(631)
            values=[]
            for i in range(n*count):
                if pattern=='tone':v=round(12000*math.sin(2*math.pi*341*i/rate)+6000*math.sin(2*math.pi*711*i/rate))
                elif pattern=='ramp':v=(i*35)%40000-20000
                elif pattern=='silence':v=0
                else:v=rng.randint(-25000,25000)
                values.append(v)
            raw=struct.pack('<%dh'%len(values),*values)
            source=root/'source.amv'
            run([gen,'-y','-v','error','-f','lavfi','-i','testsrc2=s=160x128:r=25:d=0.16',
                 '-f','s16le','-ar',rate,'-ac',1,'-i','pipe:','-c:v','amv','-c:a','adpcm_ima_amv','-block_size',n,'-f','amv',source],raw)
            meta=json.loads(run([fp,'-v','error','-select_streams','a:0','-show_packets','-show_streams','-of','json',source]))
            if meta['streams'][0]['codec_name']!='adpcm_ima_amv':raise ValueError('unexpected codec')
            original=source.read_bytes();rebuilt=bytearray(original)
            expected=run([ff,'-v','error','-i',source,'-map','0:a','-c:a','pcm_s16le','-f','s16le','pipe:1'])
            dec=bytearray();native_dec=bytearray()
            packets=meta['packets']
            if len(packets)!=count:raise ValueError('wrong packet count')
            for i,q in enumerate(packets):
                pos,size=int(q['pos']),int(q['size'])
                if size!=8+n//2:raise ValueError('wrong coded extent')
                payload=original[pos:pos+size]
                dec.extend(run([fm,'decode','adpcm_ima_amv',rate,1],payload))
                coded=run([fm,'encode','adpcm_ima_amv',rate,1],raw[i*n*2:(i+1)*n*2])
                if len(coded)!=size:raise ValueError('native packet extent')
                native_dec.extend(run([fm,'decode','adpcm_ima_amv',rate,1],coded))
                rebuilt[pos:pos+size]=coded
            if dec!=expected or len(dec)!=len(raw):raise ValueError('native decode mismatch')
            f=root/'native.amv';f.write_bytes(rebuilt)
            cross=run([ff,'-v','error','-i',f,'-map','0:a','-c:a','pcm_s16le','-f','s16le','pipe:1'])
            if cross!=native_dec:raise ValueError('independent native encode reconstruction mismatch')
            def rmse(b):
                r=struct.unpack('<%dh'%len(values),b)
                return math.sqrt(sum((x-y)**2 for x,y in zip(values,r))/len(r))
            nr,rr=rmse(cross),rmse(expected)
            if nr>rr*1.15+1:raise ValueError(f'native quantizer error {nr} > reference {rr}')
            cases.append(dict(pattern=pattern,frames=n*count,packets=count,reference_pcm_sha=digest(expected),native_pcm_sha=digest(cross),native_rmse=nr,reference_rmse=rr))
    print(json.dumps(dict(profile='mono AMV independent 882-sample block elementary codec; no native AMV mux',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,generator=a.fixture_generator_sha,cases=cases),indent=2))
if __name__=='__main__':main()
