#!/usr/bin/env python3
"""Independent differential fixture checker for the isolated R03 audio wave.
FFmpeg is a qualification oracle only; never part of Ferrum runtime.
"""
import argparse, hashlib, io, json, math, random, re, struct, subprocess, sys, tempfile, wave
from pathlib import Path


def expect(ok, msg):
    if not ok:
        raise ValueError(msg)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def command(argv, data=None):
    p=subprocess.run([str(s) for s in argv],input=data,capture_output=True,timeout=30)
    expect(p.returncode==0, f"exit {p.returncode}: {p.stderr[:500]!r}")
    return p.stdout


def pcm_wave(raw, rate, channels):
    f=io.BytesIO()
    with wave.open(f,"wb") as w:
        w.setparams((channels,2,rate,0,"NONE","not compressed"))
        w.writeframes(raw)
    return f.getvalue()


def riff_chunks(data):
    expect(data[:4]==b"RIFF" and data[8:12]==b"WAVE","not RIFF WAVE")
    expect(struct.unpack_from("<I",data,4)[0]+8==len(data),"invalid RIFF size")
    p=12
    chunks={}
    while p<len(data):
        expect(p+8<=len(data),"short chunk")
        name, size=struct.unpack_from("<4sI",data,p)
        end=p+8+size
        expect(end<=len(data),"chunk exceeds member")
        expect(name not in chunks,"duplicate fixture chunk")
        chunks[name]=data[p+8:end]
        p=end+(size&1)
    expect(p==len(data),"invalid padding")
    return chunks


def hexdump(s):
    out=bytearray()
    for line in s.splitlines():
        if ":" not in line: continue
        _,rest=line.split(":",1)
        # FFprobe splits hex bytes and ASCII with >=2 spaces.
        field=re.split(r"\s{2,}",rest.strip(),maxsplit=1)[0].replace(" ","")
        out.extend(bytes.fromhex(field))
    return bytes(out)


def adts_frames(data):
    frames=[]
    p=0
    while p<len(data):
        expect(p+7<=len(data) and data[p]==0xff and (data[p+1]&0xf0)==0xf0,"bad reference ADTS")
        n=((data[p+3]&3)<<11)|(data[p+4]<<3)|(data[p+5]>>5)
        expect(7<n<=8191 and p+n<=len(data),"invalid reference ADTS length")
        frames.append(data[p:p+n]);p+=n
    return frames


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for n in ("candidate","ffmpeg","ffprobe"):
        parser.add_argument("--"+n,type=Path,required=True)
        parser.add_argument("--"+n+"-sha",required=True)
    a=parser.parse_args()
    bins={n:getattr(a,n).resolve(strict=True) for n in ("candidate","ffmpeg","ffprobe")}
    pins={n:sha(p.read_bytes()) for n,p in bins.items()}
    for n,p in pins.items(): expect(p==getattr(a,n+"_sha"),"unexpected binary digest "+n)
    for n in ("ffmpeg","ffprobe"):
        v=command([bins[n],"-version"]).decode().splitlines()[0]
        expect(v.startswith(n+" version 9.1 "),"unexpected reference version")
    ff=bins["ffmpeg"]; fp=bins["ffprobe"]; fm=bins["candidate"]
    def ferrum(op,codec,rate,ch,data):
        return command([fm,op,codec,rate,ch],data)
    def ffraw(srcfmt,dstfmt,codec,rate,ch,data):
        return command([ff,"-hide_banner","-loglevel","error","-nostdin","-f",srcfmt,"-ar",rate,"-ac",ch,"-i","pipe:0","-c:a",codec,"-f",dstfmt,"pipe:1"],data)
    checks=[]
    def case(name,fn):
        try:
            details=fn()
            checks.append({"name":name,"result":"PASS",**details})
        except (ValueError,OSError,subprocess.TimeoutExpired,KeyError,struct.error) as e:
            checks.append({"name":name,"result":"FAIL","reason":str(e)})
    with tempfile.TemporaryDirectory(prefix="ferrum-r03-oracle-") as td:
        root=Path(td)
        rng=random.Random(301)
        for fmt,width in (("u8",1),("s16le",2),("s16be",2),("s24le",3),("s32le",4),("f32le",4),("f64le",8)):
            codec="pcm_"+fmt
            for ch in (1,2):
                count=77*ch
                if fmt.startswith("f"):
                    v=[-1.0,0.0,0.25,1.0]+[rng.uniform(-1,1) for _ in range(count-4)]
                    data=struct.pack("<"+("f" if width==4 else "d")*count,*v)
                else:data=bytes(rng.randrange(256) for _ in range(count*width))
                def direct(fmt=fmt,codec=codec,ch=ch,data=data):
                    de=ferrum("decode",codec,48000,ch,data)
                    en=ferrum("encode",codec,48000,ch,de)
                    ref=ffraw(fmt,fmt,codec,48000,ch,en)
                    expect(de==data and en==data and ref==data,"packed PCM byte mismatch")
                    return {"bytes":len(data),"sha256":sha(data)}
                case(codec+f":{ch}ch",direct)
        for fmt in ("mulaw","alaw"):
            codec="pcm_"+fmt
            def decode_all(fmt=fmt,codec=codec):
                raw=bytes(range(256))
                actual=ferrum("decode",codec,8000,1,raw)
                expected=ffraw(fmt,"s16le","pcm_s16le",8000,1,raw)
                expect(len(actual)==len(expected)==512,"G.711 decoded extent mismatch")
                expect(actual==expected,"G.711 decode mismatch")
                return {"codes":256,"decoded_sha256":sha(actual)}
            case(codec+":all_decode_codes",decode_all)
            def encode_all(fmt=fmt,codec=codec):
                raw=struct.pack("<65536h",*range(-32768,32768))
                expected=ffraw("s16le",fmt,codec,8000,1,raw)
                actual=b"".join(ferrum("encode",codec,8000,1,raw[p:p+4096]) for p in range(0,len(raw),4096))
                expect(len(actual)==len(expected)==65536,"G.711 encoded length mismatch")
                mismatch=sum(x!=y for x,y in zip(actual,expected))
                # Strict binary parity is intentional; preserve actual mismatch
                # as FAIL rather than pretending standard-law variants agree.
                expect(mismatch==0,f"{mismatch} codewords differ out of 65536")
                return {"inputs":65536,"encoded_sha256":sha(actual)}
            case(codec+":all_encode_inputs",encode_all)
        for ch in (1,2):
            def ima(ch=ch):
                align=256
                frames=1+((align-4*ch)//(4*ch))*8
                values=[int(22000*math.sin(0.13*i+0.4*c)) for i in range(frames*2) for c in range(ch)]
                raw=struct.pack("<"+"h"*len(values),*values)
                out=root/f"ima-{ch}.wav"
                command([ff,"-hide_banner","-loglevel","error","-nostdin","-f","s16le","-ar",8000,"-ac",ch,"-i","pipe:0","-c:a","adpcm_ima_wav","-block_size",align,out],raw)
                chunks=riff_chunks(out.read_bytes()); fmt=chunks[b"fmt "]
                expect(struct.unpack_from("<H",fmt)[0]==0x11,"not IMA WAV")
                actual_align=struct.unpack_from("<H",fmt,12)[0]
                expect(actual_align==align,"unexpected reference block align")
                expect(struct.unpack_from("<HI",fmt,2)==(ch,8000),"reference IMA channel/rate mismatch")
                encoded=chunks[b"data"]; expect(len(encoded)==2*align,"unexpected reference IMA block count")
                actual=b"".join(ferrum("decode","adpcm_ima_wav",8000,ch,encoded[p:p+align]) for p in range(0,len(encoded),align))
                expected=command([ff,"-hide_banner","-loglevel","error","-nostdin","-i",out,"-c:a","pcm_s16le","-f","s16le","pipe:1"])
                expect(len(actual)==len(expected)==frames*2*ch*2,"IMA decoded extent mismatch")
                if actual!=expected:
                    a16=list(struct.iter_unpack("<h",actual)); b16=list(struct.iter_unpack("<h",expected))
                    maximum=max((abs(x[0]-y[0]) for x,y in zip(a16,b16)),default=0)
                    raise ValueError(f"IMA reference decode mismatch: {len(a16)} vs {len(b16)} samples, max shared delta {maximum}")
                return {"blocks":len(encoded)//align,"decoded_bytes":len(actual),"decoded_sha256":sha(actual)}
            case(f"adpcm_ima_wav:{ch}ch",ima)
        def adts():
            raw=struct.pack("<4096h",*[int(10000*math.sin(0.1*i)) for i in range(4096)])
            encoded=command([ff,"-hide_banner","-loglevel","error","-nostdin","-f","s16le","-ar",48000,"-ac",2,"-i","pipe:0","-c:a","aac","-profile:a","aac_low","-f","adts","pipe:1"],raw)
            frames=adts_frames(encoded); expect(len(frames)>0,"no ADTS frames")
            source=root/"source.aac";source.write_bytes(encoded)
            target=root/"stripped.mka"
            command([ff,"-hide_banner","-loglevel","error","-nostdin","-i",source,"-map","0:a:0","-c:a","copy","-bsf:a","aac_adtstoasc",target])
            data=json.loads(command([fp,"-v","error","-select_streams","a:0","-show_packets","-show_streams","-show_data","-of","json",target]))
            packets=[hexdump(p["data"]) for p in data["packets"]]
            asc=hexdump(data["streams"][0]["extradata"])
            expect(len(packets)==len(frames),"reference AAC packet count mismatch")
            expect(len(asc)==2,"unexpected ASC extent")
            for frame,expected in zip(frames,packets):
                actual=command([fm,"adts-strip"],frame)
                expect(actual[:2]==asc and actual[2:]==expected,"ADTS BSF mismatch")
            return {"frames":len(frames),"asc_hex":asc.hex(),"payload_bytes":sum(map(len,packets))}
        case("aac_adtstoasc:lc-48k-stereo",adts)
    for name,p in bins.items():
        expect(sha(p.read_bytes())==pins[name],"binary changed during test")
    failed=sum(x["result"]!="PASS" for x in checks)
    print(json.dumps({"scope":"R03 narrow native audio differential; not release acceptance","binary_sha256":pins,"checks":checks,"passed":len(checks)-failed,"failed":failed,"result":"PASS" if not failed else "PARTIAL"},indent=2))
    return 0 if not failed else 1

if __name__=="__main__":
    sys.exit(main())
