#!/usr/bin/env python3
"""Native CD-XA 4-bit normal group decode; independent PSXSTR oracle transport."""
import argparse,json,random,struct,subprocess,tempfile
from pathlib import Path
from check_wave03 import run,sha,need

def material(seed,pattern,packets):
    rng=random.Random(seed);out=bytearray()
    for i in range(packets*18):
        h=bytes([(j+i)%4*16+(i*8+j)%13 for j in range(8)])
        b=rng.randbytes(112) if pattern=='noise' else bytes(112) if pattern=='zero' else bytes([0x87,0x78])*56
        out.extend(h[:4]+h[:4]+h[4:]+h[4:]+b)
    return bytes(out)

def wrap(wire,rate,ch):
    out=bytearray()
    for i in range(0,len(wire),2304):
        sector=bytearray(2352);sector[:12]=b'\0'+b'\xff'*10+b'\0';sector[15]=2
        sector[16:20]=sector[20:24]=bytes([1,1,0x64,(ch-1)+(4 if rate==18900 else 0)])
        sector[24:2328]=wire[i:i+2304];out.extend(sector)
    return out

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
        for rate in (18900,37800):
            for ch in (1,2):
                for pattern in ('noise','zero','edges'):
                    pkts=4;wire=material(rate+ch,pattern,pkts);v=Path(td)/'test.str';v.write_bytes(wrap(wire,rate,ch))
                    info=json.loads(run([fp,'-v','error','-f','psxstr','-show_packets','-show_streams','-of','json',v]))
                    # FFmpeg psxstr infers rate/channel count from XA subheader.
                    stream=info['streams'][0]
                    need(stream['codec_name']=='adpcm_xa' and int(stream['sample_rate'])==rate and stream['channels']==ch,'oracle wrong decoded geometry')
                    need(len(info['packets'])==pkts and all(int(p['size'])==2304 for p in info['packets']),'oracle wrong packet extent')
                    ref=run([ff,'-v','error','-f','psxstr','-i',v,'-c:a','pcm_s16le','-f','s16le','pipe:1'])
                    native=run([fm,'xa-decode',rate,ch,-4032//ch],wire)
                    need(native==ref and len(ref)==pkts*8064,'PCM mismatch '+str((rate,ch,pattern)))
                    cases.append(dict(rate=rate,channels=ch,pattern=pattern,packets=pkts,samples_per_channel=pkts*4032//ch,pcm_sha=sha(ref)))
    good=bytes(2304);bad_dup=bytearray(good);bad_dup[17*128]=0x20
    bad_shift=bytearray(good);bad_shift[0]=bad_shift[4]=13
    bad_filter=bytearray(good);bad_filter[0]=bad_filter[4]=0x40
    for k,args,raw in [('rate',[22050,1,0],good),('channels',[37800,3,0],good),('late_duplicate',[37800,1,0],good+bad_dup),('shift',[37800,1,0],bad_shift),('filter',[37800,1,0],bad_filter),('partial',[37800,1,0],good[:-1]),('empty',[37800,1,0],b''),('pts_overflow',[37800,2,2**63-10],good)]:
        r=subprocess.run(list(map(str,[fm,'xa-decode',*args])),input=raw,capture_output=True,timeout=10)
        need(r.returncode!=0 and not r.stdout,'accepted '+k);rejected.append(k)
    print(json.dumps(dict(profile='CD-XA 4-bit normal mono/stereo 18.9/37.8 kHz 2304-byte payload; no container claim',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
