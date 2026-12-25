#!/usr/bin/env python3
"""Independent Linux cross-read of the *actual* Windows x64 MSVC MP4 smoke artifact.

Do not execute the PE file here. Bind the downloaded executable and outputs to
the runner's report, source SHA, and pinned repository fixtures, then verify
every selected sample and the displayed clip with the same FFmpeg 9.1 oracle
as the original Linux qualification. No AAC waveform equality is claimed.
"""
import argparse
import base64
import hashlib
import json
import re
import struct
from fractions import Fraction
from pathlib import Path
from tempfile import TemporaryDirectory

from check_mp4_clip import PINS, matches, packets_by, probe, run, sec, sha, structure

NAMES = {
    "avc-aac-no-b", "avc-aac-bframes", "hevc-aac-bframes",
    "avc-negative-ctts-bframes", "avc-delayed-audio-bframes",
}
MANIFEST = Path(__file__).resolve().parents[1] / "fixtures/windows-mp4-smoke/manifest.json"

def unique_dict(items):
    result = {}
    for key, value in items:
        assert key not in result, ("duplicate JSON key", key)
        result[key] = value
    return result

def load_json(path):
    assert path.is_file() and not path.is_symlink() and path.stat().st_size < 2 * 1024 * 1024, path
    return json.loads(path.read_text(encoding="utf-8-sig"), object_pairs_hook=unique_dict)

def checked_sha(value):
    assert isinstance(value, str) and re.fullmatch(r"[a-f0-9]{64}", value), value
    return value

def keyed(items, expected):
    assert isinstance(items, list) and all(isinstance(item, dict) for item in items)
    result = {item["name"]: item for item in items}
    assert len(result) == len(items) and set(result) == expected, (set(result), expected)
    return result

def file_at(directory, name, cap):
    path = directory / name
    assert path.is_file() and not path.is_symlink(), path
    assert 0 < path.stat().st_size <= cap, path
    return path

def pe_x64(path):
    """A bounded structural check, not execution or a signature verification."""
    b = path.read_bytes()
    assert len(b) >= 64 and b[:2] == b"MZ", "MZ header"
    pos, = struct.unpack_from("<I", b, 0x3c)
    assert 64 <= pos <= len(b)-24 and b[pos:pos+4] == b"PE\0\0", "PE signature"
    machine, n, _, _, _, optlen, flags = struct.unpack_from("<HHIIIHH", b, pos+4)
    assert machine == 0x8664 and 0 < n <= 96 and flags & 2 and not flags & 0x2000, (machine,n,flags)
    opt = pos + 24
    assert optlen >= 112 and opt + optlen + n * 40 <= len(b), "PE section table bounds"
    assert struct.unpack_from("<H", b, opt)[0] == 0x20b, "PE32+"
    entry, = struct.unpack_from("<I", b, opt+16)
    subsystem, = struct.unpack_from("<H", b, opt+68)
    assert entry > 0 and subsystem == 3, "console executable"
    entry_section = False
    for i in range(n):
        off = opt + optlen + i * 40
        virtual_size, va, raw_size, raw_at = struct.unpack_from("<IIII", b, off+8)
        chars, = struct.unpack_from("<I", b, off+36)
        if raw_size:
            assert raw_at > 0 and raw_at + raw_size <= len(b), "PE section file bounds"
        if va <= entry < va + max(virtual_size, raw_size) and chars & 0x20000000:
            entry_section = True
    assert entry_section, "entry point not in executable section"
    return {"machine": "AMD64 (0x8664)", "format": "PE32+", "subsystem": "Windows CUI", "sections": n}

def video_md5(a, path, filters=None):
    cmd=[a.ffmpeg,"-v","error","-xerror","-i",path,"-map","0:v:0","-an","-fps_mode","passthrough"]
    if filters:
        cmd += ["-vf", filters]
    return [line.rsplit(",",1)[1].strip()
            for line in run(cmd+["-f","framemd5","-"]).stdout.decode().splitlines()
            if line and not line.startswith("#")]

def crossread(a, src, dst, f, report):
    name=f["name"]
    start,duration=f["start_ms"],f["duration_ms"]
    expected_start,expected_duration=Fraction(start,1000),Fraction(duration,1000)
    assert (start,duration)==(3200,20000)
    assert report["profile"]=="mp4-stream-copy-clip"
    assert report["requested_start_ms"]==start and report["requested_duration_ms"]==duration
    assert report["actual_range_kind"]=="visible_movie_timeline"
    assert report["start_policy"]=="preceding_sync_sample_preroll_or_aligned_visible_start"
    assert report["metadata_loss_allowed"] is True
    assert Fraction(report["actual_start_ticks"],report["movie_timescale"])==expected_start
    assert Fraction(report["actual_duration_ticks"],report["movie_timescale"])==expected_duration
    ir,oraw=probe(a,src,True),probe(a,dst,True)
    iv,ov=probe(a,src),probe(a,dst)
    ism,osm=structure(src),structure(dst)
    assert ism==f["source_movie"]
    assert Fraction(ism["movie_duration"],ism["movie_scale"])==Fraction(f["source_duration_ms"],1000)
    assert Fraction(osm["movie_duration"],osm["movie_scale"])==expected_duration
    assert Fraction(ov["format"]["duration"])==expected_duration
    assert len(ir["streams"])==len(oraw["streams"])==len(ism["tracks"])==len(osm["tracks"])==2
    assert [s["codec_type"] for s in ir["streams"]]==["video","audio"]
    assert [s["codec_type"] for s in oraw["streams"]]==["video","audio"]
    video,audio=iv["streams"]
    assert (video["codec_name"],video["codec_tag_string"],video["width"],video["height"],Fraction(video["avg_frame_rate"]))==(f["video_codec"],f["video_tag"],f["video_width"],f["video_height"],f["video_fps"])
    assert (audio["codec_name"],audio["profile"],int(audio["sample_rate"]),int(audio["channels"]))==(f["audio_codec"],f["audio_profile"],f["audio_sample_rate"],f["audio_channels"])
    assert (ism["tracks"][0]["ctts_version"]==1)==f["signed_ctts"]
    assert (ism["tracks"][1]["edits"][0][1]==-1)==f["delayed_audio"]
    visible=packets_by(iv,video)
    anchor=max(sec(p,"pts",video) for p in visible if "K" in p["flags"] and sec(p,"pts",video)<=expected_start)
    stats=[]
    exact_end=expected_start+expected_duration
    for k,(orig,out) in enumerate(zip(ir["streams"],oraw["streams"])):
        assert orig["codec_type"]==out["codec_type"] and orig["codec_name"]==out["codec_name"]
        fields=("codec_tag_string","profile","width","height","pix_fmt") if k==0 else ("codec_tag_string","profile","sample_rate","channels")
        assert all(orig.get(x)==out.get(x) for x in fields), (name,fields)
        left,right=packets_by(ir,orig),packets_by(oraw,out)
        first=matches(left,right)
        chosen=left[first:first+len(right)]
        shift=sec(chosen[0],"dts",orig)-sec(right[0],"dts",out)
        for q,p in zip(chosen,right):
            assert q["data_hash"]==p["data_hash"] and q["size"]==p["size"]
            assert sec(q,"dts",orig)-sec(p,"dts",out)==shift
            assert sec(q,"pts",orig)-sec(p,"pts",out)==shift
            assert sec(q,"duration",orig)==sec(p,"duration",out)
            assert ("K" in q["flags"])==("K" in p["flags"])
        i_vis,o_vis=iv["streams"][k],ov["streams"][k]
        ip,op=packets_by(iv,i_vis),packets_by(ov,o_vis)
        ih={p["data_hash"]:p for p in ip}
        raw_index={p["data_hash"]:i for i,p in enumerate(left)}
        assert len(raw_index)==len(left) and len(ih)==len(ip), "unique synthetic unit hashes"
        if k==0:
            start_key=next(p for p in ip if "K" in p["flags"] and sec(p,"pts",i_vis)==anchor)
            next_key=next((p for p in ip if "K" in p["flags"] and sec(p,"pts",i_vis)>=exact_end),None)
            assert first==raw_index[start_key["data_hash"]]
            assert first+len(right)==(raw_index[next_key["data_hash"]] if next_key else len(left))
            assert "K" in right[0]["flags"]
            assert any(sec(p,"pts",out)!=sec(p,"dts",out) for p in right)==(f["b_frames"]>0)
        else:
            intersects=[p for p in ip if sec(p,"pts",i_vis)<exact_end and sec(p,"pts",i_vis)+sec(p,"duration",i_vis)>expected_start]
            assert intersects
            assert first==max(0,raw_index[intersects[0]["data_hash"]]-1)
            assert first+len(right)==raw_index[intersects[-1]["data_hash"]]+1
        # Independently derive the single output edit from source edit mapping
        # and the first copied sample's relative (to source DTS origin) time.
        source_edits=ism["tracks"][k]["edits"]
        media=source_edits[-1][1]
        leading=source_edits[0][0] if source_edits[0][1]==-1 else 0
        src_tb=Fraction(orig["time_base"]);out_tb=Fraction(out["time_base"])
        assert src_tb==out_tb
        expected_media=Fraction(media)+(expected_start-Fraction(leading,ism["movie_scale"]))/src_tb-(sec(chosen[0],"dts",orig)-sec(left[0],"dts",orig))/src_tb
        assert expected_media.denominator==1 and expected_media>=0
        assert osm["tracks"][k]["edits"]==[[osm["movie_duration"],int(expected_media)]], (name,k,expected_media,osm)
        assert osm["tracks"][k]["ctts_version"]==ism["tracks"][k]["ctts_version"]
        # The visible source timeline must be projected by exactly one common
        # origin, permitting only the original oracle's one-clock-tick rounding.
        compared=0
        tolerance=max(Fraction(i_vis["time_base"]),Fraction(o_vis["time_base"]),Fraction(1,osm["movie_scale"]))
        for p in op:
            if "D" in p["flags"]:
                continue
            q=ih[p["data_hash"]]
            assert abs((sec(q,"pts",i_vis)-sec(p,"pts",o_vis))-expected_start)<=tolerance
            compared+=1
        assert compared>0
        if k==0:
            assert min(sec(p,"pts",o_vis) for p in op if "D" not in p["flags"])==0
        stats.append({"type":orig["codec_type"],"codec":orig["codec_name"],"first_input_sample":first,"packets":len(right),"projected_pts_compared":compared,"packet_sha256_sequence":hashlib.sha256("\n".join(p["data_hash"] for p in right).encode()).hexdigest()})
    assert stats==f["expected"]["streams"], (name,stats)
    decode=run([a.ffmpeg,"-v","error","-xerror","-i",dst,"-map","0:v:0","-map","0:a:0","-f","null","-"])
    assert not decode.stderr, decode.stderr
    source_frames=video_md5(a,src,"trim=start=3.2:end=23.2,setpts=PTS-STARTPTS")
    output_frames=video_md5(a,dst)
    assert source_frames==output_frames and len(output_frames)==500
    vhash=hashlib.sha256("\n".join(output_frames).encode()).hexdigest()
    aout=ov["streams"][1]
    pcm=run([a.ffmpeg,"-v","error","-xerror","-i",dst,"-map","0:a:0","-vn","-f","s16le","-"]).stdout
    rate,channels=int(aout["sample_rate"]),int(aout["channels"])
    assert (rate,channels)==(48000,1) and len(pcm)%(2*channels)==0
    count=len(pcm)//(2*channels)
    assert count==960000 and Fraction(count,rate)==expected_duration
    assert Fraction(aout["start_time"])==0 and Fraction(aout["duration"])==expected_duration
    actual={"audio_decode_samples_per_channel":count,"output_sha256":sha(dst),"preceding_keyframe_ms":str(anchor*1000),"streams":stats,"video_decode_exact_frames":len(output_frames),"video_decode_sha256":vhash}
    assert actual==f["expected"], (name,actual,f["expected"])
    return {"name":name,"input_sha256":sha(src),"movie":osm,"source_movie":ism,"cli_result":report,"actual_start_ms":start,"actual_duration_ms":duration,"decode":"PASS",**actual}

def main():
    if not __debug__:
        raise SystemExit("fixture checker requires assertions")
    p=argparse.ArgumentParser(description=__doc__)
    for n in ("artifact-dir","source-sha","ffmpeg","ffmpeg-sha","ffprobe","ffprobe-sha"):
        p.add_argument("--"+n,required=True)
    a=p.parse_args()
    assert re.fullmatch(r"(?:[a-f0-9]{40}|[a-f0-9]{64})",a.source_sha), "expected checkout commit SHA1/SHA256"
    for n in ("ffmpeg","ffprobe"):
        path=Path(getattr(a,n)).resolve(strict=True)
        setattr(a,n,path)
        assert sha(path)==checked_sha(getattr(a,n+"_sha"))==PINS[n]
        assert run([path,"-version"]).stdout.startswith((n+" version 9.1 ").encode())
    artifact=Path(a.artifact_dir).resolve(strict=True)
    report=load_json(artifact/"smoke.json")
    assert report["schema_version"]==1 and report["source_sha"]==a.source_sha
    assert report["platform"]=="Windows" and report["qualification"]=="WINDOWS_NATIVE_SMOKE_PASS"
    assert report["machine"]=="AMD64" and report["hardlink_filesystem"]=="NTFS"
    assert report["hardlink_identity_tested"] is True
    runner=report["runner_image"]
    assert runner["RUNNER_OS"]=="Windows" and runner["RUNNER_ARCH"]=="X64"
    assert runner["ImageOS"] and runner["ImageVersion"], "missing hosted Windows runner image identity"
    candidate=file_at(artifact,"rffmpeg.exe",128*1024*1024)
    candidate_sha=sha(candidate)
    assert candidate_sha==checked_sha(report["candidate_sha256"])
    pe=pe_x64(candidate)
    manifest=load_json(MANIFEST)
    manifest_sha=sha(MANIFEST)
    assert manifest_sha==checked_sha(report["manifest_sha256"])
    assert manifest["schema_version"]==1 and manifest["fixture_generator_sha256"]==PINS["fixture_generator"]
    assert manifest["oracle_ffmpeg_sha256"]==PINS["ffmpeg"] and manifest["oracle_ffprobe_sha256"]==PINS["ffprobe"]
    assert report["fixture_generator_sha256"]==PINS["fixture_generator"]
    fixtures=keyed(manifest["fixtures"],NAMES)
    positives=keyed(report["positives"],NAMES)
    outputs=artifact/"outputs"
    assert outputs.is_dir() and not outputs.is_symlink()
    assert {item.name for item in outputs.iterdir()}=={name+".mp4" for name in NAMES}
    required_negatives={"no-clobber-"+n for n in NAMES}|{
        "metadata-ack-required","same-file","hardlink","corrupt","truncated",
        "start-past-end","duration-past-end","zero-duration","overlap-leading-empty-edit",
    }
    negatives=report["negatives"]
    neg=keyed(negatives,required_negatives)
    base=fixtures["avc-aac-bframes"]["sha256"]
    delayed=fixtures["avc-delayed-audio-bframes"]["sha256"]
    for name,r in neg.items():
        assert type(r["exit"]) is int and r["exit"]!=0
        assert r["source_unchanged"] is True and r["output_unchanged"] is True
        assert isinstance(r["stderr"],str) and r["stderr"].strip(), name
        before=checked_sha(r["source_sha256_before"])
        assert r["source_sha256_after"]==before
        out_before=r["output_sha256_before"]
        assert r["output_sha256_after"]==out_before
        if name.startswith("no-clobber-"):
            fixture_name=name.removeprefix("no-clobber-")
            assert before==fixtures[fixture_name]["sha256"]
            assert checked_sha(out_before)==fixtures[fixture_name]["expected"]["output_sha256"]
        elif name in {"same-file","hardlink"}:
            assert before==base==checked_sha(out_before)
        elif name=="overlap-leading-empty-edit":
            assert before==delayed and out_before is None
        elif name=="corrupt":
            assert before==hashlib.sha256(b"not an ISO BMFF file\x00").hexdigest() and out_before is None
        elif name=="truncated":
            inp=base64.b64decode((MANIFEST.parent/fixtures["avc-aac-bframes"]["file"]).read_bytes(),validate=True)
            assert before==hashlib.sha256(inp[:64]).hexdigest() and out_before is None
        else:
            assert before==base and out_before is None
    cases=[]
    with TemporaryDirectory() as td:
        for name,f in fixtures.items():
            assert f["file"]==name+".mp4.b64"
            wire=file_at(MANIFEST.parent,f["file"],2*1024*1024)
            data=base64.b64decode(b"".join(wire.read_bytes().split()),validate=True)
            assert len(data)==f["size_bytes"] and hashlib.sha256(data).hexdigest()==checked_sha(f["sha256"])
            assert positives[name]["input_sha256"]==f["sha256"]
            assert positives[name]["source_unchanged"] is True and positives[name]["exit"]==0
            dst=file_at(outputs,name+".mp4",2*1024*1024)
            assert sha(dst)==checked_sha(positives[name]["output_sha256"])
            assert dst.stat().st_size==positives[name]["output_size_bytes"]
            src=Path(td)/(name+".mp4");src.write_bytes(data)
            case=crossread(a,src,dst,f,positives[name]["cli_result"])
            assert case["movie"]==positives[name]["movie"]
            cases.append(case)
    print(json.dumps({"result":"PASS_INDEPENDENT_WINDOWS_ARTIFACT_CROSSREAD","source_sha":a.source_sha,"candidate_sha256":candidate_sha,"candidate_pe":pe,"smoke_sha256":sha(artifact/"smoke.json"),"fixture_manifest_sha256":manifest_sha,"runner_image":runner,"ffmpeg_sha256":a.ffmpeg_sha,"ffprobe_sha256":a.ffprobe_sha,"fixture_generator_sha256":PINS["fixture_generator"],"cases":cases,"negative_reports":negatives,"aac_waveform_parity_claimed":False,"windows_execution":"attested by artifact smoke report; Linux cross-read did not execute PE"},indent=2))

if __name__=="__main__":
    main()
