#!/usr/bin/env python3
"""Independent reference-only PNG, FLAC frame and IMA encode cross-read fixtures."""
import argparse,hashlib,io,json,math,random,re,struct,subprocess,sys,tempfile,wave
from pathlib import Path

def need(ok,msg):
    if not ok: raise ValueError(msg)
def sha(b):return hashlib.sha256(b).hexdigest()
def run(args,data=None):
    p=subprocess.run([str(x) for x in args],input=data,capture_output=True,timeout=35)
    need(p.returncode==0,f'exit {p.returncode}: {p.stderr[:500]!r}')
    return p.stdout
def hexdump(text):
    o=bytearray()
    for line in text.splitlines():
        if ":" not in line:continue
        field=re.split(r"\s{2,}",line.split(":",1)[1].strip(),maxsplit=1)[0].replace(" ","")
        o.extend(bytes.fromhex(field))
    return bytes(o)
def streaminfo_framed(frame,pcm,rate,channels,frames):
    # Independent FLAC STREAMINFO containing precise PCM MD5, block size,
    # frame byte size and 36-bit total sample count.
    need(16<=frames<=4096 and len(frame)<1<<24,"bad STREAMINFO fixture dimensions")
    packed=(rate<<44)|((channels-1)<<41)|(15<<36)|frames
    meta=struct.pack(">HH",frames,frames)+len(frame).to_bytes(3,"big")*2+packed.to_bytes(8,"big")+hashlib.md5(pcm).digest()
    need(len(meta)==34,"bad STREAMINFO")
    return b"fLaC"+b"\x80\x00\x00\x22"+meta+frame
def wav_ima(block,rate,ch,frames):
    align=len(block)
    fmt=struct.pack("<HHIIHHHH",0x11,ch,rate,rate*align//frames,align,4,2,frames)
    def chunk(tag,body):return tag+struct.pack("<I",len(body))+body+(b"\0" if len(body)&1 else b"")
    payload=b"WAVE"+chunk(b"fmt ",fmt)+chunk(b"fact",struct.pack("<I",frames))+chunk(b"data",block)
    return b"RIFF"+struct.pack("<I",len(payload))+payload

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ("candidate","ffmpeg","ffprobe"):
        p.add_argument("--"+n,type=Path,required=True);p.add_argument("--"+n+"-sha",required=True)
    p.add_argument("--png-ffmpeg",type=Path,help="distinct optional pinned PNG/zlib-enabled reference profile")
    p.add_argument("--png-ffmpeg-sha")
    a=p.parse_args()
    need(bool(a.png_ffmpeg)==bool(a.png_ffmpeg_sha),"supply both PNG reference path and SHA")
    bins={n:getattr(a,n).resolve(strict=True) for n in ("candidate","ffmpeg","ffprobe")}
    pins={n:sha(v.read_bytes()) for n,v in bins.items()}
    for n,v in pins.items():need(v==getattr(a,n+"_sha"),"unexpected binary hash "+n)
    for n in ("ffmpeg","ffprobe"):need(run([bins[n],"-version"]).decode().splitlines()[0].startswith(n+" version 9.1 "),"wrong reference")
    ff,fp,fm=bins["ffmpeg"],bins["ffprobe"],bins["candidate"]
    png_ff=ff
    if a.png_ffmpeg:
        png_ff=a.png_ffmpeg.resolve(strict=True)
        need(sha(png_ff.read_bytes())==a.png_ffmpeg_sha,"unexpected PNG reference digest")
        need(run([png_ff,"-version"]).decode().splitlines()[0].startswith("ffmpeg version 9.1 "),"wrong PNG reference version")
    out=[]
    def case(name,fn):
        try:out.append({"name":name,"result":"PASS",**fn()})
        except (ValueError,OSError,subprocess.TimeoutExpired,KeyError,struct.error) as e:
            out.append({"name":name,"result":"FAIL","reason":str(e)})
    with tempfile.TemporaryDirectory(prefix="ferrum-compressed-oracle-") as td:
        root=Path(td)
        for pix,channels in (("gray",1),("rgb24",3),("rgba",4)):
            def image(pix=pix,channels=channels):
                cases=[]
                for w,h in ((1,1),(17,9),(64,13)):
                    raw=bytes((17 if i//(w*channels)%3==0 else (i*37+i//channels)%256) for i in range(w*h*channels))
                    native=run([fm,"video-encode","png",pix,w,h],raw)
                    ref=run([png_ff,"-hide_banner","-loglevel","error","-nostdin","-f","rawvideo","-pix_fmt",pix,"-s",f"{w}x{h}","-i","pipe:0","-frames:v",1,"-threads",1,"-aspect",f"{w}:{h}","-c:v","png","-f","image2pipe","pipe:1"],raw)
                    a=run([fm,"video-decode","png",pix,w,h],ref)
                    b=run([png_ff,"-hide_banner","-loglevel","error","-nostdin","-f","image2pipe","-c:v","png","-i","pipe:0","-frames:v",1,"-pix_fmt",pix,"-c:v","rawvideo","-threads",1,"-f","rawvideo","pipe:1"],native)
                    need(a==b==raw,f"PNG raw pixel mismatch {w}x{h}")
                    cases.append({"w":w,"h":h,"pixel_sha256":sha(raw),"native_bytes":len(native),"reference_bytes":len(ref)})
                return {"pixel_crossread":cases,"png_reference_sha256":sha(png_ff.read_bytes())}
            case("png:"+pix,image)
        def pcm_ref_decode(file):
            return run([ff,"-hide_banner","-loglevel","error","-nostdin","-i",file,"-c:a","pcm_s16le","-f","s16le","pipe:1"])
        for ch in (1,2):
            for pattern in ("constant","ramp","tone"):
                def flac(ch=ch,pattern=pattern):
                    rate=44100;frames=1024
                    if pattern=="constant":
                        values=[-1732+913*c for _ in range(frames) for c in range(ch)]
                    elif pattern=="ramp":
                        values=[-12000+19*i+73*c for i in range(frames) for c in range(ch)]
                    else: values=[round(18000*math.sin(2*math.pi*(1200+300*c)*i/rate)) for i in range(frames) for c in range(ch)]
                    raw=struct.pack("<"+"h"*len(values),*values)
                    native=run([fm,"flac-encode",rate,ch,0],raw)
                    nf=root/f"native-{ch}-{pattern}.flac";nf.write_bytes(streaminfo_framed(native,raw,rate,ch,frames))
                    need(pcm_ref_decode(nf)==raw,"reference decode of native FLAC differs")
                    rf=root/f"reference-{ch}-{pattern}.flac"
                    run([ff,"-hide_banner","-loglevel","error","-nostdin","-f","s16le","-ar",rate,"-ac",ch,"-i","pipe:0","-c:a","flac","-compression_level",0,"-frame_size",frames,rf],raw)
                    info=json.loads(run([fp,"-v","error","-select_streams","a:0","-show_packets","-show_data","-of","json",rf]))
                    decoded=bytearray();count=0
                    for packet in info["packets"]:
                        n=int(packet["duration"]);pts=int(packet["pts"])
                        need(0<n<=4096 and pts==count,"unexpected reference FLAC timing")
                        decoded.extend(run([fm,"flac-decode",rate,ch,n,pts],hexdump(packet["data"])))
                        count+=n
                    need(count==frames and decoded==raw,"native decode of reference FLAC differs")
                    return {"frames":frames,"channels":ch,"native_frame_bytes":len(native),"pcm_sha256":sha(raw),"container_bytes":len(nf.read_bytes())}
                case(f"flac:{ch}ch:{pattern}",flac)
        def flac_multi():
            rate=48000; frames=4096; ch=2
            values=[]
            for i in range(frames):
                x=round(12000*math.sin(2*math.pi*347*i/rate)+4300*math.sin(2*math.pi*799*i/rate))
                values.extend((x, max(-32768,min(32767,x//2+round(800*math.sin(2*math.pi*123*i/rate))))))
            raw=struct.pack("<"+"h"*len(values),*values)
            source=root/"reference-stereo-multi-lpc.flac"
            run([ff,"-hide_banner","-loglevel","error","-nostdin","-f","s16le","-ar",rate,"-ac",ch,"-i","pipe:0","-c:a","flac","-compression_level",8,"-lpc_type","cholesky","-frame_size",1024,source],raw)
            info=json.loads(run([fp,"-v","error","-select_streams","a:0","-show_packets","-show_data","-of","json",source]))
            converted=bytearray();count=0;types=[];assignments=[]
            for packet in info["packets"]:
                n=int(packet["duration"]);pts=int(packet["pts"])
                need(0<n<=4096 and pts==count,"reference multiblock timing mismatch")
                f=hexdump(packet["data"]);need(len(f)>=6 and f[0]==255,"unexpected FLAC header")
                # Independently locate first subframe header (no residual decoding).
                c=f[4];width=1 if c<128 else None
                if width is None:
                    # Count leading ones for the extended UTF-8 coded ordinal.
                    width=0
                    for bit in range(7,-1,-1):
                        if (c>>bit)&1:width+=1
                        else:break
                need(1<=width<=7,"unsupported reference frame-number width")
                q=4+width
                bs=f[2]>>4;sr=f[2]&15
                q+=1 if bs==6 else 2 if bs==7 else 0
                q+=1 if sr==12 else 2 if sr in (13,14) else 0
                q+=1 # CRC8
                need(q<len(f),"missing reference subframe")
                types.append((f[q]>>1)&63);assignments.append(f[3]>>4)
                converted.extend(run([fm,"flac-decode",rate,ch,n,pts],f));count+=n
            need(len(types)>=2 and count==frames and converted==raw,"multiblock FLAC decode/PTS mismatch")
            need(any(t>=32 for t in types),"fixture did not exercise first-lane LPC")
            return {"frames":frames,"packets":len(types),"first_subframe_types":types,"channel_assignments":assignments,"pcm_sha256":sha(raw)}
        case("flac:stereo-multiblock-lpc",flac_multi)
        for ch in (1,2):
            def ima(ch=ch):
                rate=8000;frames=249
                samples=[round(16000*math.sin(0.1*i+0.2*c)) for i in range(frames) for c in range(ch)]
                raw=struct.pack("<"+"h"*len(samples),*samples)
                native=run([fm,"encode","adpcm_ima_wav",rate,ch],raw)
                need(len(native)==4*ch+(frames-1)//8*4*ch,"unexpected IMA encoded block extent")
                file=root/f"ima-{ch}.wav"; file.write_bytes(wav_ima(native,rate,ch,frames))
                ref=pcm_ref_decode(file)
                actual=run([fm,"decode","adpcm_ima_wav",rate,ch],native)
                need(ref==actual and len(ref)==len(raw),"IMA independent decoder mismatch")
                decoded=struct.unpack("<"+"h"*len(samples),actual)
                rms=math.sqrt(sum((a-b)**2 for a,b in zip(samples,decoded))/len(samples))
                # This low-frequency bounded tone should be well-reconstructed;
                # no requirement that two lossy encoders emit identical codes.
                need(rms<4000,"IMA tone distortion exceeds fixture threshold")
                return {"channels":ch,"frames":frames,"coded_bytes":len(native),"pcm_sha256":sha(actual),"rms_error_lsb":rms}
            case(f"adpcm_ima_wav:encode:{ch}ch",ima)
    for n,v in bins.items():need(sha(v.read_bytes())==pins[n],"binary changed during check")
    if a.png_ffmpeg:need(sha(png_ff.read_bytes())==a.png_ffmpeg_sha,"PNG reference changed")
    failed=sum(x["result"]!="PASS" for x in out)
    print(json.dumps({"scope":"R03 wave03 narrow compressed-image/audio cross-read; no release acceptance","binary_sha256":{**pins,"png_reference":sha(png_ff.read_bytes())},"checks":out,"passed":len(out)-failed,"failed":failed,"result":"PASS" if not failed else "PARTIAL"},indent=2))
    return 1 if failed else 0
if __name__=="__main__":
    sys.exit(main())
