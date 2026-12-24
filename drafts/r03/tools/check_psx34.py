#!/usr/bin/env python3
"""Flag-zero mono PSX ADPCM elementary blocks wrapped in independently constructed VAG."""
import argparse,json,random,struct,subprocess,tempfile
from pathlib import Path
from check_wave03 import run,sha,need

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+n,required=True,type=Path);p.add_argument('--'+n+'-sha',required=True)
    a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
    for b,n in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
        need(sha(b.read_bytes())==getattr(a,n+'_sha'),'pin mismatch: '+n)
        if b!=fm:need(run([b,'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference')
    cases=[];rejected=[]
    with tempfile.TemporaryDirectory() as td:
        for rate in (8000,22050,44100,48000):
            for pattern in ('noise','zero','edges'):
                rng=random.Random(rate+33)
                blocks=[]
                for i in range(65):
                    body=rng.randbytes(14) if pattern=='noise' else bytes(14) if pattern=='zero' else bytes([0x87]*14)
                    blocks.append(bytes([(i%5)*16+i//5,0])+body)
                wire=b''.join(blocks)
                v=Path(td)/'test.vag';v.write_bytes(b'VAGp'+struct.pack('>IIII',0x20,0,len(wire),rate)+bytes(28)+wire)
                # Container is solely the reference transport; candidate receives raw blocks.
                ref=run([ff,'-v','error','-i',v,'-c:a','pcm_s16le','-f','s16le','pipe:1'])
                native=run([fm,'psx-decode',rate,1,-28],wire)
                need(native==ref and len(ref)==len(blocks)*56,'PCM mismatch '+str((rate,pattern)))
                cases.append(dict(rate=rate,pattern=pattern,blocks=len(blocks),samples=len(blocks)*28,pcm_sha=sha(ref)))
    good=bytes(16)
    for k,args,raw in [('rate',[0,1,0],good),('stereo',[22050,2,0],good),('filter',[22050,1,0],bytes([0x50])+good[1:]),('shift',[22050,1,0],bytes([0x0d])+good[1:]),('flags',[22050,1,0],bytes([0,1])+good[2:]),('partial',[22050,1,0],good[:-1]),('late_invalid',[22050,1,0],good+bytes([0x50])+good[1:]),('empty',[22050,1,0],b''),('pts_overflow',[22050,1,2**63-10],good)]:
        r=subprocess.run(list(map(str,[fm,'psx-decode',*args])),input=raw,capture_output=True,timeout=10)
        need(r.returncode!=0 and not r.stdout,'accepted '+k);rejected.append(k)
    print(json.dumps(dict(profile='PSX ADPCM flag-zero mono elementary block; no VAG container claim',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
