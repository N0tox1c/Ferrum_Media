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
    cases=[];N=1536;rate=48000;T=-37
    for codec in ('ac3','eac3'):
        for ch in (1,2):
            for shape in (('tones','chirp','transients','mix') if codec=='ac3' and ch==1 else ('tones','chirp')):
                def do(mode):
                    ns=N*6
                    def val(i,c):
                        t=i/rate; e=0.65+0.25*math.cos(2*math.pi*5*t)
                        if shape=='transients':
                            v=(.30*math.sin(2*math.pi*(486+325*c)*t)+.19*math.sin(2*math.pi*(1383+457*c)*t))*(1 if i%2304<1000 else .03)
                        elif shape=='mix':
                            v=sum((.18/(k+1))*math.sin(2*math.pi*((291+190*c)*(k+1)+36*math.sin(5*t))*t+.16*k) for k in range(7))+.13*math.sin(2*math.pi*(3700+140*c)*t)
                        elif shape=='tones':  v=.32*math.sin(2*math.pi*(377+343*c)*t)+.135*math.sin(2*math.pi*(1431+257*c)*t+0.3*c)
                        else:v=.33*math.sin(2*math.pi*((270+510*c)*t+5700*t*t))+.1*math.sin(2*math.pi*(1990+660*c)*t)*(1 if i//881%2 else .25)
                        return round(v*e*32767)
                    pcm=b''.join(struct.pack('<h',val(i,c)) for i in range(ns) for c in range(ch))
                    opts=['-hide_banner','-v','error','-nostdin'];decode=[ff,*opts,'-f',codec,'-i','pipe:0','-c:a','pcm_f32le','-f','f32le','pipe:1']
                    def packetize(data):
                        meta=json.loads(run([fp,'-v','error','-f',codec,'-show_streams','-show_packets','-of','json','pipe:0'],data))
                        st=meta['streams'][0];need(st['codec_name']==codec and st['channels']==ch and int(st['sample_rate'])==rate,'oracle stream identity')
                        packets=[];pos=0
                        for q in meta['packets']:
                            n=int(q['size']);need(int(q['pos'])==pos,'oracle packet position');packets.append(data[pos:pos+n]);pos+=n
                        need(pos==len(data) and len(packets)>=6,'packet coverage');return packets
                    def seq(pk):
                        return bytes(4)+b''.join(struct.pack('>qII',T+i*N,N,len(p))+p for i,p in enumerate(pk))
                    if mode=='decode':
                        data=run([ff,*opts,'-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:0','-c:a',codec,'-b:a','384k','-f',codec,'pipe:1'],pcm)
                        pk=packetize(data); args=[fm,'audio-sequence-decode',codec,rate,ch]
                        ref=load(run(decode,data),'f');got=load(run(args,seq(pk)),'f');scores=metrics(ref,got,ch)
                        need(min(scores)>=40,f'decode channel SNR below 40 dB: {scores}')
                        b=bytearray(pk[0]);b[-3]^=0x40
                        run(args,seq([b]),True);run(args,seq([pk[0][:-1]]),True)
                        run([fm,'audio-sequence-decode',codec,rate,3-ch],seq(pk),True)
                    else:
                        stream=run([fm,'dolby-encode',codec,rate,ch,T],pcm);need(stream[:4]==bytes(4),'encoder config');pos=4;pk=[]
                        for i in range(7):
                            ts,d,lead,tail,n=struct.unpack_from('>qIIII',stream,pos);pos+=24
                            need((ts,d,lead,tail)==(T+i*N-256,N,256 if i==0 else 0,1280 if i==6 else 0),'timing/trim mismatch')
                            pk.append(stream[pos:pos+n]);pos+=n
                        need(pos==len(stream),'trailing/short encoder data');data=b''.join(pk);need(packetize(data)==pk,'muxed packet extents')
                        ref=[v/32768 for v in load(pcm,'h')];coded=load(run(decode,data),'f');need(len(coded)==7*N*ch,'coded extent')
                        scores=metrics(ref,coded[256*ch:(256+ns)*ch],ch)
                        need(min(scores)>=25,f'encode channel SNR below 25 dB: {scores}')
                    return dict(packets=len(pk),sha256=sha(data),channel_snr_db=scores)
                for mode in (('decode',) if codec=='ac3' and ch==2 else ('encode',) if shape in ('transients','mix') else ('decode','encode')):
                    case=dict(name=f'{codec}:{mode}:{ch}:{shape}')
                    try: case.update(result='PASS',**do(mode))
                    except Exception as e:case.update(result='FAIL',reason=str(e))
                    cases.append(case)
    run([fm,'dolby-encode','ac3',rate,2,T],bytes(N*4),True)
    run([fm,'dolby-encode','eac3',rate,1,T],bytes(N*2-1),True)
    print(json.dumps({'profile':'dolby12-coded-48khz','binaries':{k:getattr(a,k+'_sha') for k in ('candidate','ffmpeg','ffprobe')},'passed':sum(c['result']=='PASS' for c in cases),'cases':cases,'rejected':['stereo-ac3-encode','incomplete-encode-frame']},indent=2));return int(any(c['result']!='PASS' for c in cases))
if __name__=='__main__':sys.exit(main())
