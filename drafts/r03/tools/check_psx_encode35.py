#!/usr/bin/env python3
"""Native PSX encoder extension. No FFmpeg encoder exists; independent decode cross-read."""
import argparse,json,math,random,struct,subprocess,tempfile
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
            for pattern in ('noise','zero','edges','impulses','ramp','steps'):
                rng=random.Random(rate+33);blocks=61;n=blocks*28
                vals=[]
                for i in range(n):
                    if pattern=='noise':v=rng.randrange(-32768,32768)
                    elif pattern=='zero':v=0
                    elif pattern=='edges':v=[-32768,32767,0,-1,1,123,-234][(i//17)%7]
                    elif pattern=='impulses':v=(32767 if i%7 else -32768) if i%59==0 else 0
                    elif pattern=='ramp':v=(i*117)%65536-32768
                    else:v=[-12001,13720,-2050,0,8001,30001][(i//99)%6]
                    vals.append(v)
                raw=struct.pack('<%dh'%n,*vals)
                wire=run([fm,'psx-encode',rate,1,-28],raw)
                need(len(wire)==blocks*16 and all(wire[i]>>4<=4 and wire[i]&15<=12 and wire[i+1]==0 for i in range(0,len(wire),16)),'PSX geometry')
                need(wire==run([fm,'psx-encode',rate,1,12],raw),'non-deterministic content')
                v=Path(td)/'test.vag';v.write_bytes(b'VAGp'+struct.pack('>IIII',0x20,0,len(wire),rate)+bytes(28)+wire)
                ref=run([ff,'-v','error','-i',v,'-c:a','pcm_s16le','-f','s16le','pipe:1'])
                native=run([fm,'psx-decode',rate,1,-28],wire)
                need(ref==native and len(ref)==len(raw),'cross-read mismatch')
                errors=[x-y for x,y in zip(vals,struct.unpack('<%dh'%n,ref))]
                peak=max(map(abs,errors));rms=math.sqrt(sum(x*x for x in errors)/n)
                need(peak<=4095 and rms<=2000,'error bound')
                if pattern=='zero':need(peak==0,'zero nonexact')
                cases.append(dict(rate=rate,pattern=pattern,blocks=blocks,samples=n,peak=peak,rms=rms,wire_sha=sha(wire),pcm_sha=sha(ref)))
    good=bytes(56)
    for k,args,raw in [('rate',[0,1,0],good),('stereo',[22050,2,0],good),('partial',[22050,1,0],good[:-1]),('late_partial',[22050,1,0],good+good[:-1]),('empty',[22050,1,0],b''),('pts_overflow',[22050,1,2**63-10],good)]:
        r=subprocess.run(list(map(str,[fm,'psx-encode',*args])),input=raw,capture_output=True,timeout=10)
        need(r.returncode!=0 and not r.stdout,'accepted '+k);rejected.append(k)
    print(json.dumps(dict(profile='PSX ADPCM encode extension; FFmpeg decoder cross-read, no FFmpeg encoder or VAG container claim',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
