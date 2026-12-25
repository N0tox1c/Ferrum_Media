#!/usr/bin/env python3
"""AC-3/E-AC-3 independent FC+LFE and FL+FR+LFE+BC native decode.
Synthetic distinct lane stimuli, including 53 Hz LFE, and foreign FFmpeg
packets with strict frame extent, CRC, geometry, and per-lane SNR checks."""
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
      for rate in (32000,44100,48000):
       for ch in (2,4):
        if rate==44100 and ch==4:continue
        for bitrate in (384,640):
         if codec=='eac3' and rate==44100 and ch==6:continue
         for shape in ('tones','chirp'):
            ns=N*8
            def val(i,c):
                t=i/rate
                if c==(1 if ch==2 else 2): return round(32767*.16*math.sin(2*math.pi*53*t))
                return round(32767*(.27*math.sin(2*math.pi*((377+343*c)*t+(5700*t*t if shape=='chirp' else 0)))+.1*math.sin(2*math.pi*(1431+257*c)*t+0.3*c)))
            pcm=b''.join(struct.pack('<h',val(i,c)) for i in range(ns) for c in range(ch))
            layout={2:'FC+LFE',4:'FL+FR+LFE+BC'}[ch]
            data=run([ff,'-v','error','-f','s16le','-ar',rate,'-ac',ch,'-channel_layout',layout,'-i','-','-c:a',codec,'-b:a',str(bitrate)+'k','-f',codec,'-'],pcm)
            meta=json.loads(run([fp,'-v','error','-f',codec,'-show_streams','-show_packets','-of','json','-'],data))
            st=meta['streams'][0];need(st['codec_name']==codec and st['channels']==ch and int(st['sample_rate'])==rate and st['channel_layout']=={2:'2 channels (FC+LFE)',4:'4 channels (FL+FR+LFE+BC)'}[ch],'oracle stream identity')
            pk=[];pos=0
            for q in meta['packets']:
                n=int(q['size']);need(int(q['pos'])==pos,'oracle packet position');pk.append(data[pos:pos+n]);pos+=n
            need(pos==len(data) and 8<=len(pk)<=9,'packet coverage')
            def seq(packets):
                return bytes(4)+b''.join(struct.pack('>qII',T+i*N,N,len(p))+p for i,p in enumerate(packets))
            args=[fm,'audio-sequence-decode',codec+'-extra-lfe',rate,ch]
            ref=load(run([ff,'-v','error','-f',codec,'-i','-','-c:a','pcm_f32le','-f','f32le','-'],data),'f')
            got=load(run(args,seq(pk)),'f');scores=metrics(ref,got,ch)
            need(min(scores)>=40,f'{codec}:{ch}:{bitrate}:{shape} decode channel SNR below 40 dB: {scores}')
            b=bytearray(pk[0]);b[-3]^=0x40
            for name,cmd,inp in [('crc',args,seq([b])),('truncated',args,seq([pk[0][:-1]])),('rate',[fm,'audio-sequence-decode',codec+'-extra-lfe',24000,ch],seq(pk)),('channels',[fm,'audio-sequence-decode',codec,rate,ch],seq(pk)),('wrong-profile',[fm,'audio-sequence-decode',codec+'-lfe',rate,ch],seq(pk))]:
                run(cmd,inp,True);rejected.append([codec,rate,ch,bitrate,shape,name])
            cases.append(dict(codec=codec,rate=rate,ch=ch,bitrate=bitrate,shape=shape,snr_db=scores,packets=len(pk),sha256=sha(data)))
    for codec in ('ac3','eac3'):
      proc=subprocess.run([str(fm),'audio-sequence-decode',codec+'-extra-lfe','44100','4'],input=bytes(4),capture_output=True,timeout=60)
      need(proc.returncode and not proc.stdout and b'no factory supports this configuration' in proc.stderr,'unqualified 44.1kHz side LFE layout must reject at probe')
      rejected.append([codec,44100,4,'unqualified-clock-layout'])
    print(json.dumps(dict(profile='Dolby FC+LFE 32/44.1/48 and FL+FR+LFE+BC 32/48 native D; 44.1kHz latter excluded, exact foreign syncframes and lane ordering',cases=cases,rejected=rejected,binaries={k:getattr(a,k+'_sha') for k in ('candidate','ffmpeg','ffprobe')})));return 0
if __name__=='__main__':sys.exit(main())
