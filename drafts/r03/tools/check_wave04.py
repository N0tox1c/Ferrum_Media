#!/usr/bin/env python3
"""Independent reference-only MS ADPCM, Targa, still GIF, TIFF and HEVC BSF checks."""
import argparse,hashlib,json,math,random,re,struct,subprocess,sys,tempfile
from pathlib import Path
def need(ok,msg):
    if not ok: raise ValueError(msg)
def sha(b):return hashlib.sha256(b).hexdigest()
def run(args,data=None):
    p=subprocess.run([str(x) for x in args],input=data,capture_output=True,timeout=40)
    need(p.returncode==0,f'exit {p.returncode}: {p.stderr[:500]!r}')
    return p.stdout
def hexdump(text):
    o=bytearray()
    for line in text.splitlines():
        if ":" not in line:continue
        field=re.split(r"\s{2,}",line.split(":",1)[1].strip(),maxsplit=1)[0].replace(" ","")
        o.extend(bytes.fromhex(field))
    return bytes(o)
def nal_units(data):
    matches=list(re.finditer(rb"\x00\x00(?:\x00)?\x01",data))
    need(matches and matches[0].start()==0,"no leading Annex B start code")
    return [data[m.end():matches[i+1].start() if i+1<len(matches) else len(data)]
            for i,m in enumerate(matches)]
def riff_chunks(data):
    need(data[:4]==b"RIFF" and data[8:12]==b"WAVE" and int.from_bytes(data[4:8],"little")+8==len(data),"invalid WAV fixture")
    p=12;out={}
    while p<len(data):
        need(p+8<=len(data),"short WAV chunk")
        tag,n=struct.unpack_from("<4sI",data,p);end=p+8+n
        need(end<=len(data) and tag not in out,"bad WAV chunk")
        out[tag]=data[p+8:end];p=end+(n&1)
    need(p==len(data),"invalid WAV extent")
    return out
def wav_ms(block,rate,ch,frames):
    align=len(block)
    pairs=[(256,0),(512,-256),(0,0),(192,64),(240,0),(460,-208),(392,-232)]
    extra=struct.pack("<HH",frames,len(pairs))+b"".join(struct.pack("<hh",*c) for c in pairs)
    fmt=struct.pack("<HHIIHHH",2,ch,rate,rate*align//frames,align,4,len(extra))+extra
    def chunk(tag,body):return tag+struct.pack("<I",len(body))+body+(b"\0" if len(body)&1 else b"")
    payload=b"WAVE"+chunk(b"fmt ",fmt)+chunk(b"fact",struct.pack("<I",frames))+chunk(b"data",block)
    return b"RIFF"+struct.pack("<I",len(payload))+payload

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ("candidate","ffmpeg","ffprobe"):
        p.add_argument("--"+n,type=Path,required=True);p.add_argument("--"+n+"-sha",required=True)
    p.add_argument("--fixture-generator",type=Path,help="local x265-enabled ffmpeg to generate HEVC fixture only (not oracle)")
    a=p.parse_args()
    bins={n:getattr(a,n).resolve(strict=True) for n in ("candidate","ffmpeg","ffprobe")}
    pins={n:sha(v.read_bytes()) for n,v in bins.items()}
    for n,v in pins.items():need(v==getattr(a,n+"_sha"),"unexpected binary hash "+n)
    for n in ("ffmpeg","ffprobe"):need(run([bins[n],"-version"]).decode().splitlines()[0].startswith(n+" version 9.1 "),"wrong reference")
    ff,fp,fm=bins["ffmpeg"],bins["ffprobe"],bins["candidate"]
    out=[]
    def case(name,fn):
        try:out.append({"name":name,"result":"PASS",**fn()})
        except (ValueError,OSError,subprocess.TimeoutExpired,KeyError,struct.error) as e:
            out.append({"name":name,"result":"FAIL","reason":str(e)})
    with tempfile.TemporaryDirectory(prefix="ferrum-legacy-oracle-") as td:
        root=Path(td)
        def decode_image(codec,pix,data):
            # Targa is only exposed through image2, not a streaming parser in
            # this reference profile; use a private one-image file.
            suffix={"targa":".tga","tiff":".tif"}[codec]
            with tempfile.NamedTemporaryFile(dir=root,suffix=suffix,delete=False) as f:
                f.write(data); path=Path(f.name)
            try:
                return run([ff,"-hide_banner","-loglevel","error","-nostdin","-i",path,"-frames:v",1,"-pix_fmt",pix,"-c:v","rawvideo","-threads",1,"-f","rawvideo","pipe:1"])
            finally:path.unlink()

        def encode_image(codec,pix,w,h,data,options):
            return run([ff,"-hide_banner","-loglevel","error","-nostdin","-f","rawvideo","-pix_fmt",pix,"-s",f"{w}x{h}","-i","pipe:0","-frames:v",1,"-threads",1,"-flags:v","+bitexact","-c:v",codec,*options,"-f","image2pipe","pipe:1"],data)
        for codec,pix,ch,options in [
                ("targa","gray",1,["-rle","1"]),("targa","bgr24",3,["-rle","1"]),("targa","bgra",4,["-rle","1"]),
                ("tiff","gray",1,["-compression_algo","packbits"]),("tiff","rgb24",3,["-compression_algo","packbits"])]:
            def image(codec=codec,pix=pix,ch=ch,options=options):
                measures=[]
                for w,h in ((1,1),(5,3),(129,7)):
                    # Alternating repeated rows and literal pixels, exercises RLE.
                    raw=bytes((17 if i//(w*ch)%3==0 else (i*37+i//ch)%256) for i in range(w*h*ch))
                    native=run([fm,"video-encode",codec,pix,w,h],raw)
                    ref=encode_image(codec,pix,w,h,raw,options)
                    a=run([fm,"video-decode",codec,pix,w,h],ref)
                    b=decode_image(codec,pix,native)
                    need(a==b==raw,f"pixel mismatch {w}x{h}")
                    measures.append({"w":w,"h":h,"pixel_sha256":sha(raw),"native_bytes":len(native),"reference_bytes":len(ref)})
                return {"pixel_crossread":measures}
            case(codec+":"+pix,image)
        def gif():
            measures=[]
            for w,h in ((1,1),(17,5),(129,7),(257,257)):
                rng=random.Random(9001)
                gray=(bytes(rng.randrange(256) for _ in range(w*h)) if w==257
                      else bytes((i*37)%256 for i in range(w*h)))
                rgb=b"".join(bytes([x,x,x]) for x in gray)
                native=run([fm,"video-encode","gif","rgb24",w,h],rgb)
                ref=run([ff,"-hide_banner","-loglevel","error","-nostdin","-f","rawvideo","-pix_fmt","gray","-s",f"{w}x{h}","-i","pipe:0","-frames:v",1,"-c:v","gif","-gifflags","0","-gifimage","1","-f","gif","-loop","-1","-final_delay","0","pipe:1"],gray)
                a=run([fm,"video-decode","gif","rgb24",w,h],ref)
                b=run([ff,"-hide_banner","-loglevel","error","-nostdin","-f","gif","-i","pipe:0","-frames:v",1,"-pix_fmt","rgb24","-c:v","rawvideo","-threads",1,"-f","rawvideo","pipe:1"],native)
                need(a==b==rgb,"GIF grayscale expanded RGB mismatch")
                measures.append({"w":w,"h":h,"native_bytes":len(native),"reference_bytes":len(ref),"pixel_sha256":sha(rgb)})
            # Exact colored palette and RGBA alpha=255 tested with reference
            # decoding native GIF; reference encoder may quantize RGB inputs.
            w,h=32,8; palette=[(11,97,195),(235,17,50),(0,255,1),(220,220,10)]
            raw=b"".join(bytes((*palette[i%4],255)) for i in range(w*h))
            native=run([fm,"video-encode","gif","rgba",w,h],raw)
            b=run([ff,"-hide_banner","-loglevel","error","-nostdin","-f","gif","-i","pipe:0","-frames:v",1,"-pix_fmt","rgba","-c:v","rawvideo","-threads",1,"-f","rawvideo","pipe:1"],native)
            need(b==raw,"GIF palette cross-read mismatch")
            return {"gray_both_directions":measures,"opaque_rgba_reference_decode_sha256":sha(raw)}
        case("gif:still-opaque",gif)
        def ff_pcm(file):
            return run([ff,"-hide_banner","-loglevel","error","-nostdin","-i",file,"-c:a","pcm_s16le","-f","s16le","pipe:1"])
        for ch in (1,2):
            def ms(ch=ch):
                rate=8000;align=256;frames=2+2*(align-7*ch)//ch
                samples=[round(16000*math.sin(0.1*i+0.2*c)) for i in range(frames) for c in range(ch)]
                raw=struct.pack("<"+"h"*len(samples),*samples)
                native=run([fm,"encode","adpcm_ms",rate,ch],raw)
                need(len(native)==align,"native MS block extent mismatch")
                nf=root/f"native-ms-{ch}.wav";nf.write_bytes(wav_ms(native,rate,ch,frames))
                native_dec=run([fm,"decode","adpcm_ms",rate,ch],native)
                ref_dec=ff_pcm(nf);need(ref_dec==native_dec and len(ref_dec)==len(raw),"MS native block external decode mismatch")
                decoded=struct.unpack("<"+"h"*len(samples),ref_dec)
                rms=math.sqrt(sum((a-b)**2 for a,b in zip(samples,decoded))/len(samples));need(rms<4000,"MS fixture distortion threshold")
                rf=root/f"ref-ms-{ch}.wav"
                run([ff,"-hide_banner","-loglevel","error","-nostdin","-f","s16le","-ar",rate,"-ac",ch,"-i","pipe:0","-c:a","adpcm_ms","-block_size",align,rf],raw*2)
                chunks=riff_chunks(rf.read_bytes());encoded=chunks[b"data"]; fmt=chunks[b"fmt "]
                need(struct.unpack_from("<H",fmt)[0]==2 and struct.unpack_from("<HI",fmt,2)==(ch,rate) and struct.unpack_from("<H",fmt,12)[0]==align and len(encoded)==align*2,"reference MS format/block mismatch")
                decoded2=b"".join(run([fm,"decode","adpcm_ms",rate,ch],encoded[p:p+align]) for p in range(0,len(encoded),align))
                need(decoded2==ff_pcm(rf) and len(decoded2)==len(raw)*2,"MS reference blocks native decode mismatch")
                return {"channels":ch,"frames_per_block":frames,"native_bytes":len(native),"rms_error_lsb":rms,"ref_decoded_sha256":sha(decoded2)}
            case(f"adpcm_ms:{ch}ch",ms)
        def ms_extreme():
            # Deterministic stress case independently found in review:
            # repeated maximum adaptation followed by decay and quiet codes.
            codes=[8]*5+[0]*80+[1,15]*20+[0]
            need(len(codes)%2==0,"bad MS stress fixture")
            packet=struct.pack("<Bhhh",0,32767,800,-500)+bytes((codes[i]<<4)|codes[i+1] for i in range(0,len(codes),2))
            frames=2+len(codes)
            file=root/"ms-extreme.wav";file.write_bytes(wav_ms(packet,8000,1,frames))
            expected=ff_pcm(file)
            actual=run([fm,"decode","adpcm_ms",8000,1],packet)
            need(len(actual)==2*frames and actual==expected,"MS adaptive step stress mismatch")
            return {"frames":frames,"coded_bytes":len(packet),"pcm_sha256":sha(actual)}
        case("adpcm_ms:extreme-adaptation",ms_extreme)
        if a.fixture_generator:
            def hevc():
                gen=a.fixture_generator.resolve(strict=True);version=run([gen,"-version"]).decode().splitlines()[0]
                path=root/"hevc.mp4";w=h=64
                data=bytes((i*31+i//7)%256 for i in range((w*h+2*(w//2)*(h//2))*3))
                run([gen,"-hide_banner","-loglevel","error","-nostdin","-f","rawvideo","-pix_fmt","yuv420p","-video_size",f"{w}x{h}","-framerate",25,"-i","pipe:0","-frames:v",3,"-c:v","libx265","-profile:v","main","-preset","ultrafast","-x265-params","pools=none:frame-threads=1:info=0:bframes=0:keyint=2:min-keyint=2:scenecut=0","-pix_fmt","yuv420p",path],data)
                info=json.loads(run([fp,"-v","error","-select_streams","v:0","-show_streams","-show_packets","-show_data","-of","json",path]))
                hvcc=hexdump(info["streams"][0]["extradata"]);packets=[hexdump(p["data"]) for p in info["packets"]]
                need(len(packets)==3 and hvcc[0]==1,"unexpected generated HVCC fixture")
                expected=run([ff,"-hide_banner","-loglevel","error","-nostdin","-i",path,"-map","0:v:0","-c:v","copy","-bsf:v","hevc_mp4toannexb","-f","hevc","pipe:1"])
                actual=b"".join(run([fm,"hevc-bsf"],struct.pack(">I",len(hvcc))+hvcc+p) for p in packets)
                na,nb=nal_units(actual),nal_units(expected)
                need(na==nb,f"NAL sequence mismatch native types {[(x[0]>>1)&63 for x in na]}, reference {[(x[0]>>1)&63 for x in nb]}")
                # Independently decode both Annex B streams with the reference.
                def pixels(nals):
                    return run([ff,"-hide_banner","-loglevel","error","-nostdin","-f","hevc","-i","pipe:0","-pix_fmt","yuv420p","-threads",1,"-c:v","rawvideo","-f","rawvideo","pipe:1"],nals)
                pa,pb=pixels(actual),pixels(expected)
                need(pa==pb and len(pa)==len(data),"reference decoded HEVC pixels mismatch")
                return {"packets":len(packets),"nals":len(na),"nal_types":[(x[0]>>1)&63 for x in na],"pixel_sha256":sha(pa),"pixel_bytes":len(pa),"fixture_generator_version":version,"fixture_generator_sha256":sha(gen.read_bytes())}
            case("hevc_mp4toannexb:main-three-au",hevc)
        else:out.append({"name":"hevc_mp4toannexb:main-three-au","result":"NOT_RUN","reason":"fixture generator absent"})
    for n,v in bins.items():need(sha(v.read_bytes())==pins[n],"binary changed during check")
    failed=sum(x["result"]!="PASS" for x in out)
    print(json.dumps({"scope":"R03 wave04 narrow legacy/image/BSF cross-read; no release acceptance","binary_sha256":pins,"checks":out,"passed":len(out)-failed,"not_passed":failed,"result":"PASS" if not failed else "PARTIAL"},indent=2))
    return 1 if failed else 0
if __name__=="__main__":sys.exit(main())
