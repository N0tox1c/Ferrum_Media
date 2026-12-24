#!/usr/bin/env python3
"""Independent ISO BMFF clip qualification on deterministic synthetic test patterns.
FFmpeg/ffprobe9.1 are external oracles only; system FFmpeg generator makes AVC/HEVC.
No original media or runtime FFmpeg dependency. All comparisons use exact packet hashes/ticks.
"""
import argparse
import hashlib
import json
from fractions import Fraction
from pathlib import Path
import struct
import subprocess
from tempfile import TemporaryDirectory

PINS = {
    "ffmpeg": "fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651",
    "ffprobe": "4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154",
    "fixture_generator": "51ed6e2755d9e0a99607670e0783784be02bde417c933e7fc41ec5693b450983",
}

def sha(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()

def run(args, ok=True, timeout=120):
    p = subprocess.run([str(x) for x in args], capture_output=True, timeout=timeout)
    if ok:
        assert p.returncode == 0, (args, p.returncode, p.stderr[-2500:].decode(errors="replace"))
    return p

def probe(a, path, raw=False, packets=True):
    cmd = [a.ffprobe, "-v", "error"]
    if raw:
        cmd += ["-ignore_editlist", "1"]
    cmd += ["-show_streams", "-show_format"]
    if packets:
        cmd += ["-show_packets", "-show_data_hash", "sha256"]
    return json.loads(run(cmd + ["-of", "json", path]).stdout)

def boxes(b, start=0, end=None):
    if end is None:
        end = len(b)
    while start < end:
        assert end-start >= 8
        n, kind = struct.unpack_from(">I4s", b, start)
        h = 8
        if n == 1:
            n = struct.unpack_from(">Q", b, start+8)[0]
            h = 16
        elif n == 0:
            n = end-start
        assert h <= n <= end-start, (kind, n, end-start)
        yield kind, start+h, start+n
        start += n
    assert start == end

def child(b, box, kind):
    matches = [x for x in boxes(b, box[1], box[2]) if x[0] == kind]
    assert len(matches) <= 1
    return matches[0] if matches else None

def structure(path):
    b = path.read_bytes()
    moov = next(x for x in boxes(b) if x[0] == b"moov")
    mvhd = child(b, moov, b"mvhd")
    assert mvhd
    v = b[mvhd[1]]
    assert v in (0, 1)
    scale = struct.unpack_from(">I", b, mvhd[1]+(20 if v else 12))[0]
    duration = struct.unpack_from(">Q" if v else ">I", b, mvhd[1]+(24 if v else 16))[0]
    tracks = []
    for trak in (x for x in boxes(b, moov[1], moov[2]) if x[0] == b"trak"):
        mdia = child(b, trak, b"mdia")
        minf = child(b, mdia, b"minf")
        stbl = child(b, minf, b"stbl")
        ctts = child(b, stbl, b"ctts")
        edts = child(b, trak, b"edts")
        elst = child(b, edts, b"elst") if edts else None
        edits = []
        if elst:
            v = b[elst[1]]
            assert v in (0, 1)
            n = struct.unpack_from(">I", b, elst[1]+4)[0]
            p = elst[1]+8
            for _ in range(n):
                dur, media, integer, frac = struct.unpack_from(">Qqhh" if v else ">Iihh", b, p)
                assert (integer, frac) == (1, 0)
                edits.append([dur, media])
                p += 20 if v else 12
            assert p == elst[2]
        tracks.append({"ctts_version": b[ctts[1]] if ctts else None, "edits": edits})
    return {"movie_scale": scale, "movie_duration": duration, "tracks": tracks}

def make(a, path, codec, bf, negative=False, delayed=False, video_only=False):
    cmd = [a.fixture_generator, "-v", "error", "-f", "lavfi", "-i", "testsrc2=s=96x64:r=25:d=26"]
    if not video_only:
        if delayed:
            cmd += ["-itsoffset", "0.4"]
        cmd += ["-f", "lavfi", "-i", "anoisesrc=c=white:a=0.08:r=48000:d=25.6:seed=42" if delayed else "anoisesrc=c=white:a=0.08:r=48000:d=26:seed=42"]
    cmd += ["-c:v", "libx264" if codec == "h264" else "libx265", "-preset", "ultrafast", "-g", "50", "-keyint_min", "50", "-sc_threshold", "0", "-bf", str(bf)]
    if codec == "hevc":
        cmd += ["-x265-params", "pools=1:frame-threads=1:keyint=50:min-keyint=50:scenecut=0:open-gop=0:log-level=error", "-tag:v", "hvc1"]
    if not video_only:
        cmd += ["-c:a", "aac", "-b:a", "64k"]
    cmd += ["-threads", "2", "-movflags", "+faststart" + ("+negative_cts_offsets" if negative else ""), "-y", path]
    run(cmd)

def packets_by(doc, stream):
    return [p for p in doc["packets"] if p["stream_index"] == stream["index"]]

def sec(p, field, stream):
    return int(p[field]) * Fraction(stream["time_base"])

def matches(src, dst):
    ss = [p["data_hash"] for p in src]
    ds = [p["data_hash"] for p in dst]
    assert ds
    starts = [i for i in range(len(ss)-len(ds)+1) if ss[i] == ds[0] and ss[i:i+len(ds)] == ds]
    assert len(starts) == 1, (len(ss),len(ds),starts)
    return starts[0]

def clip(a, src, dst, start, duration, ack=True):
    cmd = [a.candidate, "clip", "-i", src, "--start-ms", str(start), "--duration-ms", str(duration)]
    if ack:
        cmd.append("--allow-metadata-loss")
    return cmd + [dst]

def qualified(a, src, dst, name, start=3200, duration=20000):
    r = run(clip(a, src, dst, start, duration))
    assert dst.is_file() and dst.stat().st_size>0
    ir, oraw = probe(a, src, True), probe(a, dst, True)
    iv, ov = probe(a, src), probe(a, dst)
    ism, osm = structure(src), structure(dst)
    assert Fraction(osm["movie_duration"], osm["movie_scale"]) == Fraction(duration,1000), osm
    assert Fraction(ov["format"]["duration"]) == Fraction(duration,1000), ov["format"]
    assert len(ir["streams"]) == len(oraw["streams"])
    video = next(s for s in iv["streams"] if s["codec_type"] == "video")
    visible = packets_by(iv,video)
    # Derive chosen anchor from actual input presentation timestamps, not CLI output.
    anchor = max(sec(p,"pts",video) for p in visible if "K" in p["flags"] and sec(p,"pts",video) <= Fraction(start,1000))
    report = json.loads(r.stdout)
    expected_start = Fraction(report["actual_start_ticks"],report["movie_timescale"])
    assert expected_start in (Fraction(start,1000),anchor)
    assert Fraction(report["actual_duration_ticks"],report["movie_timescale"])==Fraction(duration,1000)
    assert report["requested_start_ms"]==start and report["requested_duration_ms"]==duration
    # Prefer and require the exact visible edit window for these supported fixtures.
    assert expected_start==Fraction(start,1000),report
    for t in osm["tracks"]:
        assert t["edits"] and sum(e[0] for e in t["edits"])==osm["movie_duration"],t
    stats = []
    for orig, out in zip(ir["streams"], oraw["streams"]):
        assert orig["codec_type"] == out["codec_type"] and orig["codec_name"] == out["codec_name"]
        left,right = packets_by(ir,orig),packets_by(oraw,out)
        first = matches(left,right)
        chosen = left[first:first+len(right)]
        shift = sec(chosen[0],"dts",orig)-sec(right[0],"dts",out)
        for q,p in zip(chosen,right):
            assert q["data_hash"] == p["data_hash"] and q["size"] == p["size"]
            assert sec(q,"dts",orig)-sec(p,"dts",out) == shift
            assert sec(q,"pts",orig)-sec(p,"pts",out) == shift
            assert sec(q,"duration",orig) == sec(p,"duration",out)
            assert ("K" in q["flags"]) == ("K" in p["flags"])
        if orig["codec_type"] == "video":
            assert "K" in right[0]["flags"], right[0]
            key_hash=next(p["data_hash"] for p in visible if "K" in p["flags"] and sec(p,"pts",video)==anchor)
            assert right[0]["data_hash"]==key_hash
            if "bframes" in name or "hevc" in name:
                assert any(sec(p,"pts",out)!=sec(p,"dts",out) for p in right)
        # Compare actual projected timeline (honouring edit lists), independently
        # of raw media rebasing. Non-discard packets must lie on the source
        # timeline shifted by a common video-keyframe presentation origin.
        i_vis=next(s for s in iv["streams"] if s["index"]==orig["index"])
        o_vis=next(s for s in ov["streams"] if s["index"]==out["index"])
        ip=packets_by(iv,i_vis);op=packets_by(ov,o_vis)
        input_hashes={p["data_hash"]:p for p in ip}
        compared=0
        tolerance=max(Fraction(i_vis["time_base"]),Fraction(o_vis["time_base"]),Fraction(1,osm["movie_scale"]))
        for p in op:
            if "D" in p["flags"]:
                continue
            q=input_hashes.get(p["data_hash"])
            assert q is not None, p
            assert abs((sec(q,"pts",i_vis)-sec(p,"pts",o_vis))-expected_start)<=tolerance, (orig["codec_type"],q,p,expected_start)
            compared+=1
        assert compared>0
        if orig["codec_type"]=="video":
            assert min(sec(p,"pts",o_vis) for p in op if "D" not in p["flags"])==0
        stats.append({"type":orig["codec_type"],"codec":orig["codec_name"],"first_input_sample":first,"packets":len(right),"projected_pts_compared":compared,"packet_sha256_sequence":hashlib.sha256("\n".join(p["data_hash"] for p in right).encode()).hexdigest()})
    # External independent decode/playback. Strict error handling, no material
    # returned to user. Synthetic generated test patterns only.
    decode=run([a.ffmpeg,"-v","error","-xerror","-i",dst,"-map","0:v:0","-map","0:a:0?","-f","null","-"])
    assert not decode.stderr, decode.stderr
    def video_md5(path, filters=None):
        cmd=[a.ffmpeg,"-v","error","-xerror","-i",path,"-map","0:v:0","-an","-fps_mode","passthrough"]
        if filters:
            cmd+=["-vf",filters]
        cmd+=["-f","framemd5","-"]
        return [line.rsplit(",",1)[1].strip() for line in run(cmd).stdout.decode().splitlines() if line and not line.startswith("#")]
    source_frames=video_md5(src,f"trim=start={float(expected_start)}:end={float(expected_start+Fraction(duration,1000))},setpts=PTS-STARTPTS")
    output_frames=video_md5(dst)
    assert len(source_frames)==duration*25//1000 and source_frames==output_frames,(name,len(source_frames),len(output_frames))
    audio=next((x for x in ov["streams"] if x["codec_type"]=="audio"),None)
    pcm_count=None
    if audio:
        # AAC waveform is decoder-state-dependent, so compare exact duration
        # and channel cardinality, not decoded PCM equality to source.
        pcm=run([a.ffmpeg,"-v","error","-xerror","-i",dst,"-map","0:a:0","-vn","-f","s16le","-"]).stdout
        rate,channels=int(audio["sample_rate"]),int(audio["channels"])
        assert len(pcm)%(2*channels)==0
        pcm_count=len(pcm)//(2*channels)
        assert Fraction(pcm_count,rate)==Fraction(duration,1000),(name,pcm_count,rate)
        assert Fraction(audio["start_time"])==0 and Fraction(audio["duration"])==Fraction(duration,1000)
    return {"audio_decode_samples_per_channel":pcm_count,"video_decode_exact_frames":len(output_frames),"video_decode_sha256":hashlib.sha256("\n".join(output_frames).encode()).hexdigest(),"preceding_keyframe_ms":str(anchor*1000),"name":name,"input_sha256":sha(src),"output_sha256":sha(dst),"requested_start_ms":start,"actual_start_ms":str(expected_start*1000),"requested_duration_ms":duration,"movie":osm,"source_movie":ism,"streams":stats,"decode":"PASS","cli_stdout":r.stdout.decode(errors="replace")[:2000],"cli_stderr":r.stderr.decode(errors="replace")[:2000]}

def main():
    if not __debug__:
        raise SystemExit("fixture checker requires assertions")
    p=argparse.ArgumentParser(description=__doc__)
    for n in ("candidate","candidate-sha","ffmpeg","ffmpeg-sha","ffprobe","ffprobe-sha","fixture-generator","fixture-generator-sha"):
        p.add_argument("--"+n,required=True)
    a=p.parse_args()
    for n in ("candidate","ffmpeg","ffprobe","fixture_generator"):
        path=Path(getattr(a,n)).resolve();setattr(a,n,path)
        assert sha(path)==getattr(a,n+"_sha")
        if n in PINS:
            assert sha(path)==PINS[n]
    cases=[];rejected=[]
    with TemporaryDirectory() as td:
        d=Path(td)
        for name,codec,bf in [("avc-aac-no-b","h264",0),("avc-aac-bframes","h264",3),("hevc-aac-bframes","hevc",2)]:
            src=d/(name+".mp4");dst=d/(name+"-clip.mp4")
            make(a,src,codec,bf)
            cases.append(qualified(a,src,dst,name))
        src=d/"avc-negative-ctts-bframes.mp4";dst=d/"avc-negative-ctts-clip.mp4"
        make(a,src,"h264",3,negative=True)
        assert any(t["ctts_version"]==1 for t in structure(src)["tracks"])
        cases.append(qualified(a,src,dst,"avc-negative-ctts-bframes"))
        src=d/"avc-delayed-audio-bframes.mp4";dst=d/"avc-delayed-audio-clip.mp4"
        make(a,src,"h264",3,delayed=True)
        assert any(t["edits"] and t["edits"][0][1]==-1 for t in structure(src)["tracks"])
        cases.append(qualified(a,src,dst,"avc-delayed-audio-bframes",start=3200))
        src=d/"avc-aac-bframes.mp4"
        def reject(name,source,output,start=3200,duration=20000,ack=True):
            original=sha(output) if output.exists() else None
            before=sha(source) if source.exists() else None
            r=run(clip(a,source,output,start,duration,ack),ok=False)
            assert r.returncode != 0,(name,r.stdout,r.stderr)
            assert (sha(output) if output.exists() else None)==original,name
            assert (sha(source) if source.exists() else None)==before,name
            rejected.append({"name":name,"exit":r.returncode,"stderr":r.stderr.decode(errors="replace")[:1000]})
        reject("overlap-leading-empty-edit",d/"avc-delayed-audio-bframes.mp4",d/"overlap-empty.mp4",start=0)
        reject("metadata-ack-required",src,d/"noack.mp4",ack=False)
        existing=d/"exists.mp4";existing.write_bytes(b"do not replace")
        reject("no-clobber",src,existing)
        reject("same-file",src,src)
        corrupt=d/"corrupt.mp4";corrupt.write_bytes(src.read_bytes()[:64])
        reject("corrupt",corrupt,d/"corrupt-out.mp4")
        reject("start-past-end",src,d/"past-end.mp4",start=30000)
        reject("duration-past-end",src,d/"too-long.mp4",duration=30000)
        reject("zero-duration",src,d/"zero.mp4",duration=0)
        assert not list(d.glob(".fm-r02-*.tmp"))
    print(json.dumps({"profile":"native non-fragmented MP4 stream-copy clip with explicit metadata-loss acknowledgement; synthetic fixtures only","candidate":a.candidate_sha,"ffmpeg":a.ffmpeg_sha,"ffprobe":a.ffprobe_sha,"fixture_generator":a.fixture_generator_sha,"cases":cases,"rejected":rejected},indent=2))

if __name__=="__main__":
    main()
