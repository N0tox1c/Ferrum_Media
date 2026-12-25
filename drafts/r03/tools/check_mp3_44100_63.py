#!/usr/bin/env python3
"""Verify finite MP3 44.1 kHz CBR encoding and explicit gapless timing using FFmpeg 9.1."""
import argparse
import hashlib
import json
import math
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

RATE=44100
SPF=1152
LEAD=1057
FRAME_BYTES=417
REM=42300
RECORD=struct.Struct(">qqIQQI")


def require(ok, msg):
    if not ok:
        raise ValueError(msg)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def run(argv, data=None, success=True):
    p=subprocess.run(list(map(str,argv)),input=data,capture_output=True,timeout=180)
    if success:
        require(p.returncode==0, f'exit {p.returncode}: {p.stderr[:500]!r}')
    else:
        require(p.returncode!=0 and not p.stdout,'unexpected success/nonempty output')
    return p.stdout


def pcm(n,ch):
    # Distinct bounded audio tones, with amplitude ramps and multiple
    # frequency components to detect silence, swapping and timing drift.
    out=[]
    for i in range(n):
        t=i/RATE
        env=min(1.,(i+1)/80,(n-i)/80)
        for c in range(ch):
            f=440+440*c
            a=env*(.48*math.sin(2*math.pi*f*t)+.18*math.sin(2*math.pi*(1703-432*c)*t+.7))
            out.append(round(a*32767))
    return struct.pack('<'+'h'*len(out),*out),out


def gated_pcm(n,ch):
    # Alternating 60 ms tone bursts and silence; abrupt envelope and chirp
    # challenge block switching, reservoir transients and channel identity.
    out=[]
    segment=RATE*3//50
    for i in range(n):
        t=i/RATE
        on=(i//segment)%2==0
        for c in range(ch):
            f=350+420*c
            a=(.55*math.sin(2*math.pi*(f*t+450*t*t))+.13*math.sin(2*math.pi*(2300+700*c)*t)) if on else 0
            out.append(round(a*32767))
    return struct.pack('<'+'h'*len(out),*out),out


def transcript(data,n,ch,start):
    require(len(data)>=8 and data[:4]==b'M3E1','missing M3E1 transcript')
    count,=struct.unpack_from('>I',data,4)
    require(count==math.ceil((n+LEAD)/SPF) and count>=2,'wrong coded frame count')
    off=8
    packets=[]
    trailing=count*SPF-LEAD-n
    for i in range(count):
        require(off+RECORD.size<=len(data),'truncated packet record')
        pts,dts,duration,lead,trail,length=RECORD.unpack_from(data,off)
        off+=RECORD.size
        require((pts,dts,duration)==(start-LEAD+i*SPF,start-LEAD+i*SPF,SPF),'packet timing mismatch')
        require((lead,trail)==(LEAD if i==0 else 0,trailing if i==count-1 else 0),'incorrect skip annotation')
        padding=((i+1)*REM//RATE)!=(i*REM//RATE)
        require(length==FRAME_BYTES+padding and off+length<=len(data),'wrong coded frame extent')
        p=data[off:off+length]
        off+=length
        # Independently parse MPEG-1, Layer III, CBR128, 44.1kHz, no CRC or byte padding.
        require(p[0]==255 and p[1]==0xfb and (p[2]&0xfc)==0x90 and bool(p[2]&2)==padding,'MPEG audio header mismatch')
        require((p[3]>>6==3)==(ch==1),'channel mode mismatch')
        require(p[4+(17 if ch==1 else 32):4+(17 if ch==1 else 32)+4] not in (b'Info',b'Xing'),'muxer metadata slipped into audio packets')
        if i==0:
            require((p[4]<<1)|(p[5]>>7)==0,'first frame depends on absent reservoir')
        packets.append(p)
    require(off==len(data),'trailing bytes in transcript')
    return b''.join(packets),count,trailing


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','ffprobe'):
        parser.add_argument('--'+name,type=Path,required=True)
        parser.add_argument('--'+name+'-sha',required=True)
    a=parser.parse_args()
    bins={name:getattr(a,name).resolve(strict=True) for name in ('candidate','ffmpeg','ffprobe')}
    pins={name:sha(path.read_bytes()) for name,path in bins.items()}
    for name,v in pins.items():
        require(v==getattr(a,name+'_sha'),'binary SHA mismatch: '+name)
    for name in ('ffmpeg','ffprobe'):
        require(run([bins[name],'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference version')
    fm,ff,fp=(bins[x] for x in ('candidate','ffmpeg','ffprobe'))
    cases=[]
    with tempfile.TemporaryDirectory(prefix='ferrum-mp3-') as td:
        path=Path(td)/'coded.mp3'
        inputs=[(f'{n}x{ch}',n,ch,pts,pcm(n,ch),False)
                for n,ch,pts in ((1152,1,-777),(2305,2,900),(12000,1,-17),(44100,2,0),(96000,1,12345),(55391,2,12),(56543,1,34))]
        inputs.append(('gated-44100x2',44100,2,-300,gated_pcm(44100,2),True))
        for name,n,ch,pts,(raw,src),gated in inputs:
            t=run([fm,'mp3-sequence-encode',RATE,ch,pts],raw)
            coded,count,trail=transcript(t,n,ch,pts)
            path.write_bytes(coded)
            streams=json.loads(run([fp,'-v','error','-f','mp3','-count_packets','-show_streams','-of','json',path]))['streams']
            require(len(streams)==1,'wrong stream count')
            s=streams[0]
            require((s.get('codec_name'),s.get('sample_rate'),s.get('channels'),s.get('nb_read_packets'))
                    ==('mp3',str(RATE),ch,str(count)),'oracle stream shape/count mismatch')
            decoded=run([ff,'-nostdin','-v','error','-xerror','-f','mp3','-c:a','mp3float','-threads','1','-i',path,
                         '-map','0:a:0','-c:a','pcm_f32le','-f','f32le','pipe:1'])
            require(len(decoded)==count*SPF*ch*4,'decoded coded sample count mismatch')
            allpcm=struct.unpack('<'+'f'*(len(decoded)//4),decoded)
            require(all(math.isfinite(x) for x in allpcm),'non-finite reference decoded PCM')
            trimmed=allpcm[LEAD*ch:(count*SPF-trail)*ch]
            require(len(trimmed)==len(src),'gapless sample count mismatch')
            metrics=[]
            silence_rms=[]
            for c in range(ch):
                x=[v/32768 for v in src[c::ch]]
                y=trimmed[c::ch]
                err=sum((a-b)**2 for a,b in zip(x,y))
                power=sum(a*a for a in x)
                snr=10*math.log10(power/max(err,1e-20))
                require(snr>=15.0,f'decoded quality/timing mismatch ch{c}, SNR={snr}')
                metrics.append(round(snr,4))
                if gated:
                    segment=RATE*3//50
                    quiet=[v for i,v in enumerate(y) if (i//segment)%2 and 576<=i%segment<segment-576]
                    rms=math.sqrt(sum(v*v for v in quiet)/len(quiet))
                    require(rms<=0.03,f'interior silence leakage too large ch{c}, RMS={rms}')
                    silence_rms.append(round(rms,6))
            cases.append({'name':f'mp3-cbr:{name}','result':'PASS','input_samples_per_channel':n,
                          'coded_frames':count,'leading':LEAD,'trailing':trail,'coded_bytes':len(coded),
                          'decoded_samples_per_channel':count*SPF,'snr_db':metrics,'interior_silence_rms':silence_rms,'source_sha256':sha(raw),
                          'coded_sha256':sha(coded),'decoded_sha256':sha(decoded),'transcript_sha256':sha(t)})
        for tag,r,ch,p,raw in (
            ('rate',22050,1,0,bytes(2304)),('channels',RATE,3,0,bytes(6912)),
            ('partial',RATE,2,0,bytes(4607)),('short',RATE,1,0,bytes(2302)),
            ('over-limit',RATE,1,0,bytes(2*96001)),('timestamp-underflow',RATE,1,-2**63,bytes(2304))):
            run([fm,'mp3-sequence-encode',r,ch,p],raw,success=False)
            cases.append({'name':'mp3-reject:'+tag,'result':'PASS','scope':'CLI profile self-regression'})
    print(json.dumps({'scope':'MPEG-1 Layer III CBR128 44.1kHz mono/stereo finite epoch; elementary audio packets and Ferrum gapless side data, no muxing/VBR/codec-wide parity',
                      'reference_decoder':'mp3float','sha256':pins,'cases':cases,'passed':len(cases)},indent=2))
    return 0


if __name__=='__main__':
    try:
        sys.exit(main())
    except (ValueError,OSError,KeyError,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}))
        sys.exit(1)
