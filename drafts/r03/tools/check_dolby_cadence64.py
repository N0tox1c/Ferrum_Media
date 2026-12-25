#!/usr/bin/env python3
"""A/52 native packet decode and independent cross-decode of encoder output.
The encoder's -256 packet clock / declared 256 skip, not an optimized lag,
defines the independent sample alignment. Each lane is checked separately.
"""
import argparse, array, hashlib, json, math, struct, subprocess, sys
from pathlib import Path

def sha(b): return hashlib.sha256(b).hexdigest()
def need(ok,msg):
    if not ok: raise ValueError(msg)
def run(args,data=b'',reject=False):
    p=subprocess.run(list(map(str,args)),input=data,capture_output=True,timeout=90)
    if reject: need(p.returncode and not p.stdout,f"expected rejection: {args[1:]}");return
    need(p.returncode==0,f"{args[1:]}: {p.stderr[:600]!r}")
    return p.stdout
def load(raw,typecode):
    a=array.array(typecode);a.frombytes(raw)
    if sys.byteorder!='little':a.byteswap()
    return a
def metrics(a,b,ch):
    need(len(a)==len(b) and len(a)>0,'PCM extent mismatch')
    scores=[]
    for c in range(ch):
        x=a[c::ch];y=b[c::ch]
        need(all(math.isfinite(z) for z in y),'non-finite sample')
        power=sum(z*z for z in x);err=sum((u-v)**2 for u,v in zip(x,y))
        need(power>1,'inactive channel')
        scores.append(round(10*math.log10(power/max(err,1e-26)),3))
    return scores
def main():
    arg=argparse.ArgumentParser()
    for k in ('candidate','ffmpeg','ffprobe'):
        arg.add_argument('--'+k,type=Path,required=True);arg.add_argument('--'+k+'-sha',required=True)
    a=arg.parse_args();fm,ff,fp=[getattr(a,k).resolve(strict=True) for k in ('candidate','ffmpeg','ffprobe')]
    for k,b in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]:need(sha(b.read_bytes())==getattr(a,k+'_sha'),k+' SHA mismatch')
    for k,b in [('ffmpeg',ff),('ffprobe',fp)]:need(run([b,'-version']).decode().startswith(k+' version 9.1 '),k+' not 9.1')
    cases=[];rejected=[];N=1536;T=-37
    for codec in ('ac3','eac3'):
      for rate in (44100,):
       for ch in ((1,) if codec=='ac3' else (1,2)):
        for shape in ('tones','chirp','transients','mix'):
            frames=98 if shape=='tones' else 49
            ns=N*(frames-1)
            def val(i,c):
                t=i/rate;e=0.65+0.25*math.cos(2*math.pi*5*t)
                if shape=='tones': v=.32*math.sin(2*math.pi*(377+343*c)*t)+.135*math.sin(2*math.pi*(1431+257*c)*t+0.3*c)
                elif shape=='chirp':v=.33*math.sin(2*math.pi*((270+510*c)*t+5700*(t%0.15)**2))+.1*math.sin(2*math.pi*(1990+660*c)*t)*(1 if i//881%2 else .25)
                elif shape=='transients':v=(.30*math.sin(2*math.pi*(486+325*c)*t)+.19*math.sin(2*math.pi*(1383+457*c)*t))*(1 if i%2304<1000 else .03)
                else:v=sum((.18/(k+1))*math.sin(2*math.pi*((291+190*c)*(k+1)+36*math.sin(5*t))*t+.16*k) for k in range(7))+.13*math.sin(2*math.pi*(3700+140*c)*t)
                return round(v*e*32767)
            pcm=b''.join(struct.pack('<h',val(i,c)) for i in range(ns) for c in range(ch))
            args=[fm,'dolby-encode',codec,rate,ch,T]
            stream=run(args,pcm);need(stream[:4]==bytes(4),'encoder config');pos=4;pk=[]
            for i in range(frames):
                ts,d,lead,tail,n=struct.unpack_from('>qIIII',stream,pos);pos+=24
                need((ts,d,lead,tail)==(T+i*N-256,N,256 if i==0 else 0,1280 if i==frames-1 else 0),'timing/trim mismatch')
                pk.append(stream[pos:pos+n]);pos+=n
                need(n==1670+2*(((i+1)*45)//49-(i*45)//49),'exact fractional frame cadence')
            need(pos==len(stream),'trailing/short encoder data');data=b''.join(pk)
            need(len(data)*44100*8==frames*N*384000,'exact cumulative bit rate')
            meta=json.loads(run([fp,'-v','error','-f',codec,'-show_streams','-show_packets','-of','json','-'],data))
            st=meta['streams'][0];need(st['codec_name']==codec and st['channels']==ch and int(st['sample_rate'])==rate,'oracle stream identity')
            need(len(meta['packets'])==frames and [int(x['size']) for x in meta['packets']]==[len(x) for x in pk],'packet coverage')
            out=load(run([ff,'-v','error','-f',codec,'-i','-','-c:a','pcm_f32le','-f','f32le','-'],data),'f');ref=[v/32768 for v in load(pcm,'h')]
            need(len(out)==frames*N*ch,'coded extent')
            scores=metrics(ref,out[256*ch:(256+ns)*ch],ch)
            need(min(scores)>=25,f'{codec}:{rate}:{ch}:{shape} SNR below 25dB: {scores}')
            for name,cmd,inp in [('partial',args,pcm[:-2]),('rate',[fm,'dolby-encode',codec,24000,ch,T],pcm),('bad-ch',[fm,'dolby-encode',codec,rate,3,T],pcm),('clock',[fm,'dolby-encode',codec,rate,ch,-2**63+1],pcm)]:
                run(cmd,inp,True);rejected.append([codec,rate,ch,shape,name])
            cases.append(dict(codec=codec,rate=rate,ch=ch,shape=shape,snr_db=scores,packets=len(pk),sha256=sha(data)))
    print(json.dumps(dict(profile='Dolby full-rate 44.1kHz exact CBR384 fractional cadence, fixed priming/trailing',cases=cases,rejected=rejected,binaries={k:getattr(a,k+'_sha') for k in ('candidate','ffmpeg','ffprobe')})));return 0
if __name__=='__main__':sys.exit(main())
