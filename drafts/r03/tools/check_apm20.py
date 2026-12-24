#!/usr/bin/env python3
"""Real FFmpeg 9.1 Ubisoft IMA APM packet comparisons, no native mux."""
import argparse,json,math,random,struct,subprocess,tempfile
from pathlib import Path
from check_pcm_wire13 import digest,run
from check_wave03 import hexdump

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
    with tempfile.TemporaryDirectory() as td:
        root=Path(td)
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
                source=root/'ref.apm'
                run([ff,'-y','-v','error','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:','-c:a','adpcm_ima_apm','-block_size',n*ch//2,'-f','apm',source],raw)
                meta=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_data','-of','json',source]))
                stream=meta['streams'][0];packet,=meta['packets'];pos,size=int(packet['pos']),int(packet['size'])
                if hexdump(stream['extradata'])!=bytes(28):raise ValueError('APM cookie must specify zero predictor state')
                if stream['codec_name']!='adpcm_ima_apm' or stream['channels']!=ch or size!=n*ch//2 or int(packet['duration'])!=n:raise ValueError('wrong APM descriptor')
                ref=source.read_bytes()
                if pos+size!=len(ref):raise ValueError('APM case does not cover all coded bytes')
                diagnostics=[]
                def decode(file):
                    q=subprocess.run([str(ff),'-v','error','-i',str(file),'-c:a','pcm_s16le','-f','s16le','pipe:1'],capture_output=True,timeout=30)
                    if q.returncode!=0 or len(q.stdout)!=len(raw):raise ValueError('incomplete reference decode')
                    msg=q.stderr.decode().strip()
                    if msg:raise ValueError(f'unexpected reference diagnostic: {msg}')
                    diagnostics.append(bool(msg))
                    return q.stdout
                expected=decode(source)
                decoded=run([fm,'decode','adpcm_ima_apm',rate,ch],ref[pos:pos+size])
                native=run([fm,'encode','adpcm_ima_apm',rate,ch],raw)
                rebuilt=root/'native.apm';rebuilt.write_bytes(ref[:pos]+native+ref[pos+size:])
                cross=decode(rebuilt)
                if decoded!=expected or cross!=run([fm,'decode','adpcm_ima_apm',rate,ch],native):raise ValueError('APM exact reconstruction mismatch')
                codes=bytes(range(256))*(size//256)
                rebuilt.write_bytes(ref[:pos]+codes+ref[pos+size:])
                oracle=decode(rebuilt)
                if oracle!=run([fm,'decode','adpcm_ima_apm',rate,ch],codes):raise ValueError('APM octet decode mismatch')
                def rmse(b):
                    r=struct.unpack('<%dh'%len(values),b)
                    return math.sqrt(sum((x-y)**2 for x,y in zip(values,r))/len(r))
                nr,rr=rmse(cross),rmse(expected)
                if nr>rr*1.15+1:raise ValueError(f'native quantizer error {nr} > reference {rr}')
                cases.append(dict(channels=ch,pattern=pattern,frames=n,ref_pcm_sha=digest(expected),native_pcm_sha=digest(cross),all_codes_pcm_sha=digest(oracle),native_rmse=nr,reference_rmse=rr,oracle_diagnostics=diagnostics))
    print(json.dumps(dict(profile='IMA Ubisoft APM mono/stereo grouped octets persistent state; no APM mux',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases),indent=2))
if __name__=='__main__':main()
