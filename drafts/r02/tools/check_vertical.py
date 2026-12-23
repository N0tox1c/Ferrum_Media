#!/usr/bin/env python3
"""Independent small WAV fixture oracle and actual draft CLI checks (no FFmpeg dependency)."""
import argparse
import hashlib
import io
import json
import math
from pathlib import Path
import struct
import subprocess
import sys
import tempfile
import wave
from fractions import Fraction


def wav(frames, rate, channels):
    raw = b"".join(struct.pack("<" + "h"*channels, *f) for f in frames)
    with io.BytesIO() as buf:
        with wave.open(buf, "wb") as w:
            w.setnchannels(channels)
            w.setsampwidth(2)
            w.setframerate(rate)
            w.writeframes(raw)
        return buf.getvalue()


def samples(data):
    with wave.open(io.BytesIO(data), "rb") as w:
        ch, rate, frame_count = w.getnchannels(), w.getframerate(), w.getnframes()
        assert w.getsampwidth() == 2
        raw = w.readframes(frame_count)
        assert len(raw) == frame_count*ch*2
        return rate, ch, list(struct.iter_unpack("<"+"h"*ch, raw))


def round_signed(value):
    magnitude = abs(value)
    q, remainder = divmod(magnitude.numerator, magnitude.denominator)
    return (q + (2*remainder >= magnitude.denominator)) * (-1 if value < 0 else 1)


def model(src, in_rate, out_rate):
    if not src:
        return []
    count = (len(src)*out_rate + in_rate - 1)//in_rate
    out=[]
    for i in range(count):
        p = Fraction(i*in_rate, out_rate)
        j = p.numerator//p.denominator
        t = p-j
        end = min(j+1, len(src)-1)
        out.append(tuple(round_signed(Fraction(a)*(1-t)+Fraction(b)*t)
                         for a,b in zip(src[j],src[end])))
    return out


def digest(data):
    return hashlib.sha256(data).hexdigest()


CASES = (
    ("identity", 48000, 48000, 2, [(0,32767),(-32768,1),(3,-3)]),
    ("upsample", 2, 4, 1, [(-3,), (0,), (3,)]),
    ("downsample", 5, 2, 2, [(-32768,32767),(0,0),(1,-1),(32767,-32768),(7,8),(9,10)]),
    ("empty", 48000, 44100, 1, []),
    ("single", 44100, 48000, 1, [(-32768,)]),
    ("multi-block", 48000, 32000, 2, [(((i*97)%65536)-32768, ((i*271)%65536)-32768) for i in range(3101)]),
)


def run(args, stdin=None):
    return subprocess.run([str(x) for x in args], input=stdin,
                          capture_output=True, timeout=30, check=False)


def fixture_records():
    records = []
    for name,ir,orr,ch,src in CASES:
        input_bytes = wav(src,ir,ch)
        expected = model(src,ir,orr)
        output_bytes = wav(expected,orr,ch)
        assert samples(input_bytes) == (ir,ch,src)
        assert samples(output_bytes) == (orr,ch,expected)
        records.append(dict(name=name,input_sha256=digest(input_bytes),
            expected_sha256=digest(output_bytes),input_frames=len(src),
            output_frames=len(expected),input_rate=ir,output_rate=orr,channels=ch))
    return records


def assert_probe(data, rate, channels, frames, skipped):
    parsed=json.loads(data)
    assert isinstance(parsed,dict)
    assert parsed.get("format") == "wav"
    assert parsed.get("codec") == "pcm_s16le"
    assert parsed.get("header_only") is True
    for key, value in (("sample_rate",rate),("channels",channels),
                       ("frames",frames),("skipped_chunks",skipped)):
        assert type(parsed.get(key)) is int and parsed[key] == value, (key,parsed)


def verify_cli(converter, prober):
    checks=[]
    quality={}
    with tempfile.TemporaryDirectory(prefix="ferrum-r02-check-") as directory:
        root=Path(directory)
        for name,ir,orr,ch,src in CASES:
            source=root/(name+".wav")
            target=root/(name+"-out.wav")
            raw=wav(src,ir,ch)
            source.write_bytes(raw)
            result=run([converter,"-i",source,"-ar",str(orr),target])
            assert result.returncode==0, (name,result.stderr)
            assert result.stdout==b"", (name,"unexpected stdout")
            expected=(orr,ch,model(src,ir,orr))
            assert samples(target.read_bytes())==expected, name
            assert source.read_bytes()==raw, name
            checks.append(name+":file")
            result=run([converter,"-i","-","-ar",str(orr),"-"],raw)
            assert result.returncode==0, (name,result.stderr)
            assert samples(result.stdout)==expected, name
            checks.append(name+":pipe")
            result=run([prober,target])
            assert result.returncode==0, (name,result.stderr)
            assert_probe(result.stdout,orr,ch,len(expected[2]),0)
            checks.append(name+":probe-json")
            result=run([prober,"-"],target.read_bytes())
            assert result.returncode==0, (name,result.stderr)
            assert_probe(result.stdout,orr,ch,len(expected[2]),0)
            checks.append(name+":probe-pipe")
            before=target.read_bytes()
            result=run([converter,"-i",source,target])
            assert result.returncode!=0 and target.read_bytes()==before, name
            checks.append(name+":no-overwrite")
        malformed=root/"bad.wav"
        missing=root/"must-not-exist.wav"
        malformed.write_bytes(b"RIFF\x24\x00\x00\x00WAVE")
        assert run([converter,"-i",malformed,missing]).returncode!=0
        assert not missing.exists()
        checks.append("malformed:no-publish")
        assert run([converter,"-i","-","-unknown","-"],b"").returncode!=0
        checks.append("unsupported-option")
        raw=wav([(9,),(12,)],8000,1)
        # Truncated payload is not header preflight failure; output file must
        # still never be published, and a pipe must report incomplete output.
        trunc=root/"truncated.wav"
        trunc.write_bytes(raw[:-1])
        result=run([converter,"-i",trunc,missing])
        assert result.returncode!=0 and not missing.exists()
        checks.append("truncated:no-publish")
        result=run([converter,"-i","-","-"],raw[:-1])
        assert result.returncode!=0 and 0 < len(result.stdout) < len(raw)
        checks.append("truncated:partial-pipe")
        chunk=b"JUNK"+struct.pack("<I",2)+b"ok"
        annotated=raw[:4]+struct.pack("<I",len(raw)-8+len(chunk))+raw[8:12]+chunk+raw[12:]
        metadata=root/"metadata.wav"
        metadata.write_bytes(annotated)
        result=run([prober,metadata])
        assert result.returncode==0
        assert_probe(result.stdout,8000,1,2,1)
        result=run([converter,"-i",metadata,missing])
        assert result.returncode!=0 and not missing.exists()
        checks.append("metadata:strict-no-publish")
        result=run([converter,"-i",metadata,"--allow-metadata-loss",missing])
        assert result.returncode==0 and samples(missing.read_bytes())==samples(raw)
        checks.append("metadata:explicit-opt-in")
        cancelled=root/"cancelled.wav"
        result=run([converter,"-i",metadata,"--allow-metadata-loss","--timeout-ms","0",cancelled])
        assert result.returncode!=0 and not cancelled.exists()
        assert b"Timeout" in result.stderr
        checks.append("deadline:no-publish")
        result=run([converter,"-i","-","--timeout-ms","0","-"],raw)
        assert result.returncode!=0 and result.stdout==b"" and b"Timeout" in result.stderr
        checks.append("deadline:empty-pipe")
        plan_dest=root/"explain-only.wav"
        result=run([converter,"-i",metadata,"--allow-metadata-loss","-ar","16000","--resampler","bandlimited","--explain-plan",plan_dest])
        assert result.returncode==0 and not plan_dest.exists(),result.stderr
        plan=json.loads(result.stdout)
        assert plan["profile"]=="riff-pcm16le" and plan["header_only"] is True
        assert plan["nodes"]==["source","wav_demux","pcm_decode","resample","pcm_encode","wav_mux","sink"]
        assert plan["input_rate"]==8000 and plan["output_rate"]==16000
        assert plan["input_frames"]==2 and plan["output_frames"]==4 and plan["resampler"]=="bandlimited"
        assert plan["payload_budget_bytes"]==16384 and plan["skipped_chunks"]==1
        checks.append("explain:typed-plan-no-output")
        # Independent quality sanity check, not bit-exact reference parity.
        # Well below / above the new output Nyquist, exclude edge transient.
        def tone(freq):
            return [(round(12000*math.sin(2*math.pi*freq*i/48000)),) for i in range(4800)]
        def rms(interior):
            return math.sqrt(sum(x[0]*x[0] for x in interior)/len(interior))
        low, high = tone(1000), tone(10000)
        measures=[]
        for signal in (low,high):
            result=run([converter,"-i","-","-ar","16000","--resampler","bandlimited","-"],wav(signal,48000,1))
            assert result.returncode==0,result.stderr
            rate,ch,frames=samples(result.stdout)
            assert (rate,ch,len(frames))==(16000,1,1600)
            measures.append(rms(frames[100:-100]))
        expected_rms=12000/math.sqrt(2)
        assert abs(measures[0]/expected_rms-1)<0.03, measures
        assert measures[1]<expected_rms*0.04, measures
        quality={"input_rate":48000,"output_rate":16000,
                 "passband_hz":1000,"alias_test_hz":10000,
                 "input_tone_rms":expected_rms,"passband_output_rms":measures[0],
                 "alias_output_rms":measures[1],
                 "alias_attenuation_db":20*math.log10(expected_rms/measures[1]) if measures[1]>0 else None,
                 "interior_frames":1400,"zero_alias_measurement":measures[1]==0}
        checks.append("bandlimited:passband-and-alias-rejection")
        result=run([converter,"-i","-","--resampler","bandlimited","-"],raw)
        assert result.returncode==0 and samples(result.stdout)==samples(raw)
        checks.append("bandlimited:identity")
        result=run([converter,"-i","-","-ar","1000","--resampler","bandlimited","-"],wav(low,48000,1))
        assert result.returncode!=0 and result.stdout==b""
        checks.append("bandlimited:unsupported-ratio-preflight")

        assert not list(root.glob(".fm-r02-*.tmp"))
        checks.append("normal-stage-cleanup")

    return checks,quality


def main():
    if not __debug__:
        raise SystemExit("fixture checker requires assertions enabled (no -O)")
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--rffmpeg",type=Path)
    parser.add_argument("--rffprobe",type=Path)
    args=parser.parse_args()
    if bool(args.rffmpeg)!=bool(args.rffprobe):
        parser.error("both executable paths or neither are required")
    report={"scope":"R02_DRAFT_CLI_ONLY","release_authorized":False,
            "fixture_oracle":fixture_records(),"runtime":"NOT_RUN"}
    if args.rffmpeg:
        converter,prober=args.rffmpeg.resolve(),args.rffprobe.resolve()
        report["binary_sha256"]={str(p):digest(p.read_bytes()) for p in (converter,prober)}
        try:
            report["checks"],report["quality"]=verify_cli(converter,prober)
            report["runtime"]="PASS"
        except (AssertionError,OSError,ValueError,subprocess.TimeoutExpired) as exc:
            report["runtime"]="FAIL"
            report["error"]=str(exc)
        if any(digest(Path(p).read_bytes())!=expected for p,expected in report["binary_sha256"].items()):
            report["runtime"]="FAIL"
            report["error"]="candidate binary changed"
    print(json.dumps(report,indent=2))
    return 1 if report["runtime"]=="FAIL" else 0


if __name__=="__main__":
    sys.exit(main())
