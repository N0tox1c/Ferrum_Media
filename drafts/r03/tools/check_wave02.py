#!/usr/bin/env python3
"""Independent rawvideo/image/H264 BSF differential fixtures, reference-only."""
import argparse,hashlib,json,random,re,struct,subprocess,sys,tempfile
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

# Independent layout description: (plane family, stored lane width, alpha).
LAYOUTS={
 "gray":("gray",1,False),"gray10le":("gray",2,False),"gray12le":("gray",2,False),"gray16le":("gray",2,False),"gray16be":("gray",2,False),
 "rgb24":("rgb",1,False),"bgr24":("rgb",1,False),"rgba":("rgb",1,True),"bgra":("rgb",1,True),
 "rgb48le":("rgb",2,False),"rgb48be":("rgb",2,False),"rgba64le":("rgb",2,True),"rgba64be":("rgb",2,True),
 "yuv420p":("420",1,False),"yuv422p":("422",1,False),"yuv444p":("444",1,False),
 "nv12":("420",1,False),"nv21":("420",1,False),"p010le":("420",2,False),"p016le":("420",2,False),"p016be":("420",2,False),
 "yuv420p10le":("420",2,False),"yuv420p10be":("420",2,False),"yuv420p12le":("420",2,False),
 "yuv420p12be":("420",2,False),"yuv420p16le":("420",2,False),"yuv420p16be":("420",2,False),
 "yuv422p10le":("422",2,False),"yuv422p10be":("422",2,False),"yuv444p12le":("444",2,False),
 "yuv444p12be":("444",2,False),"yuv444p16le":("444",2,False),"yuv444p16be":("444",2,False),
 "yuva420p":("420",1,True),"yuva420p10le":("420",2,True),"yuva420p10be":("420",2,True),
 "yuva444p16le":("444",2,True),"yuva444p16be":("444",2,True),
}
def extent(fmt,w,h):
    family,b,alpha=LAYOUTS[fmt]
    if family=="gray":return w*h*b
    if family=="rgb":return w*h*b*(4 if alpha else 3)
    cw=w if family=="444" else (w+1)//2
    ch=(h+1)//2 if family=="420" else h
    return (w*h*(2 if alpha else 1)+2*cw*ch)*b

def nal_units(data):
    matches=list(re.finditer(rb"\x00\x00(?:\x00)?\x01",data))
    need(matches and matches[0].start()==0,"no leading Annex B start code")
    return [data[m.end():matches[i+1].start() if i+1<len(matches) else len(data)]
            for i,m in enumerate(matches)]

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ("candidate","ffmpeg","ffprobe"):
        p.add_argument("--"+n,type=Path,required=True);p.add_argument("--"+n+"-sha",required=True)
    p.add_argument("--fixture-generator",type=Path,help="optional local x264-enabled ffmpeg to generate H264 fixture only (not oracle)")
    a=p.parse_args()
    bins={n:getattr(a,n).resolve(strict=True) for n in ("candidate","ffmpeg","ffprobe")}
    pins={n:sha(v.read_bytes()) for n,v in bins.items()}
    for n,v in pins.items():need(v==getattr(a,n+"_sha"),"unexpected binary hash "+n)
    for n in ("ffmpeg","ffprobe"):
        need(run([bins[n],"-version"]).decode().splitlines()[0].startswith(n+" version 9.1 "),"wrong reference")
    ff,fp,fm=bins["ffmpeg"],bins["ffprobe"],bins["candidate"]
    out=[]
    def case(name,fn):
        try:out.append({"name":name,"result":"PASS",**fn()})
        except (ValueError,OSError,subprocess.TimeoutExpired,KeyError,struct.error) as e:
            out.append({"name":name,"result":"FAIL","reason":str(e)})
    def ferrum(op,codec,pixel,w,h,data):
        return run([fm,op,codec,pixel,w,h],data)
    def ff_from_raw(codec,fmt,w,h,data,outfmt):
        return run([ff,"-hide_banner","-loglevel","error","-nostdin","-threads",1,"-f","rawvideo","-pixel_format",fmt,"-video_size",f"{w}x{h}","-framerate",25,"-i","pipe:0","-frames:v",1,"-threads",1,"-c:v",codec,"-pix_fmt",fmt,"-f",outfmt,"pipe:1"],data)
    def ff_decode_image(codec,fmt,data):
        return run([ff,"-hide_banner","-loglevel","error","-nostdin","-threads",1,"-f","image2pipe","-c:v",codec,"-i","pipe:0","-frames:v",1,"-threads",1,"-c:v","rawvideo","-pix_fmt",fmt,"-f","rawvideo","pipe:1"],data)
    rng=random.Random(302)
    for fmt in LAYOUTS:
        def raw(fmt=fmt):
            w,h=5,3
            data=bytes(rng.randrange(256) for _ in range(extent(fmt,w,h)))
            a=ferrum("video-decode","rawvideo",fmt,w,h,data)
            b=ferrum("video-encode","rawvideo",fmt,w,h,a)
            c=ff_from_raw("rawvideo",fmt,w,h,b,"rawvideo")
            need(a==b==c==data,"raw plane/payload mismatch")
            return {"width":w,"height":h,"bytes":len(data),"pixel_sha256":sha(data)}
        case("rawvideo:"+fmt,raw)
    for codec,fmt in [("pgm","gray"),("ppm","rgb24"),("bmp","bgr24"),("qoi","rgb24"),("qoi","rgba")]:
        def image(codec=codec,fmt=fmt):
            cases=[]
            for w,h in [(1,2),(5,3),(17,9)]:
                n=extent(fmt,w,h)
                # Repeated pixels, small differences, independent channels and
                # arbitrary first sample bytes exercise image framing/opcodes.
                data=bytes((201 if i//9%4==0 else (i*37+i//3)%256) for i in range(n))
                image=ferrum("video-encode",codec,fmt,w,h,data)
                fmt_out=ff_decode_image(codec,fmt,image)
                ref_image=ff_from_raw(codec,fmt,w,h,data,"image2pipe")
                back=ferrum("video-decode",codec,fmt,w,h,ref_image)
                own=ferrum("video-decode",codec,fmt,w,h,image)
                need(fmt_out==back==own==data,f"image raster mismatch {w}x{h}")
                cases.append({"width":w,"height":h,"pixels_sha256":sha(data),"native_bytes":len(image),"reference_bytes":len(ref_image)})
            return {"pixel_crossread":cases}
        case(f"{codec}:{fmt}",image)
    if a.fixture_generator:
        def h264():
            gen=a.fixture_generator.resolve(strict=True)
            version=run([gen,"-version"]).decode().splitlines()[0]
            with tempfile.TemporaryDirectory(prefix="ferrum-avcc-fixture-") as td:
                path=Path(td)/"fixture.mp4"
                w,h=32,24
                data=bytes((i*31+i//7)%256 for i in range(extent("yuv420p",w,h)*3))
                run([gen,"-hide_banner","-loglevel","error","-nostdin","-f","rawvideo","-pixel_format","yuv420p","-video_size",f"{w}x{h}","-framerate",25,"-i","pipe:0","-frames:v",3,"-c:v","libx264","-profile:v","baseline","-preset","ultrafast","-tune","zerolatency","-x264-params","keyint=2:min-keyint=2:scenecut=0:bframes=0","-pix_fmt","yuv420p",path],data)
                info=json.loads(run([fp,"-v","error","-select_streams","v:0","-show_streams","-show_packets","-show_data","-of","json",path]))
                avcc=hexdump(info["streams"][0]["extradata"])
                packets=[hexdump(p["data"]) for p in info["packets"]]
                need(len(packets)==3 and avcc[0]==1,"unexpected generated AVCC fixture")
                expected=run([ff,"-hide_banner","-loglevel","error","-nostdin","-i",path,"-map","0:v:0","-c:v","copy","-bsf:v","h264_mp4toannexb","-f","h264","pipe:1"])
                actual=b"".join(run([fm,"h264-bsf"],struct.pack(">I",len(avcc))+avcc+p) for p in packets)
                na,nb=nal_units(actual),nal_units(expected)
                need(na==nb,f"NAL sequence mismatch native types {[x[0]&31 for x in na]}, reference {[x[0]&31 for x in nb]}")
                return {"packets":len(packets),"nals":len(na),"nal_types":[x[0]&31 for x in na],"normalized_sha256":sha(b"".join(struct.pack(">I",len(x))+x for x in na)),
                        "fixture_generator_version":version,"fixture_generator_sha256":sha(gen.read_bytes()),"reference_only":True}
        case("h264_mp4toannexb:baseline-three-au",h264)
    else:out.append({"name":"h264_mp4toannexb:baseline-three-au","result":"NOT_RUN","reason":"fixture generator absent"})
    for n,v in bins.items():need(sha(v.read_bytes())==pins[n],"binary changed during check")
    failed=sum(x["result"]!="PASS" for x in out)
    print(json.dumps({"scope":"R03 wave02 rawvideo/image/BSF narrow profile; no release acceptance","binary_sha256":pins,"checks":out,"passed":len(out)-failed,"not_passed":failed,"result":"PASS" if not failed else "PARTIAL"},indent=2))
    return 1 if failed else 0
if __name__=="__main__":sys.exit(main())
