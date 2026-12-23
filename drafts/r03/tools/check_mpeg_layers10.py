#!/usr/bin/env python3
"""Qualification of the explicit Layer I/II aligned MPEG audio parser profiles."""
import argparse
import hashlib
import json
import math
import struct
import subprocess
import sys
import tempfile
from pathlib import Path
from fractions import Fraction


def sha(data):
    return hashlib.sha256(data).hexdigest()


def require(ok, message):
    if not ok:
        raise ValueError(message)


def run(args, data=None, fail=False):
    p = subprocess.run([str(x) for x in args], input=data, capture_output=True, timeout=60)
    if fail:
        require(p.returncode != 0 and not p.stdout, "unsupported/truncated frame returned data")
        return b""
    require(p.returncode == 0, f"exit {p.returncode}: {p.stderr[:500]!r}")
    return p.stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("candidate", "ffmpeg", "ffprobe"):
        parser.add_argument("--" + name, type=Path, required=True)
        parser.add_argument("--" + name + "-sha", required=True)
    a = parser.parse_args()
    bins = {n: getattr(a, n).resolve(strict=True) for n in ("candidate", "ffmpeg", "ffprobe")}
    pins = {n: sha(b.read_bytes()) for n, b in bins.items()}
    for n, h in pins.items():
        require(h == getattr(a, n + "_sha"), "binary digest mismatch: " + n)
    for n in ("ffmpeg", "ffprobe"):
        require(run([bins[n], "-version"]).decode().splitlines()[0].startswith(n + " version 9.1 "), "wrong oracle version")
    fm, ff, fp = (bins[n] for n in ("candidate", "ffmpeg", "ffprobe"))
    opts = ["-hide_banner", "-loglevel", "error", "-nostdin"]
    cases = []

    def record(name, fn):
        try:
            cases.append({"name": name, "result": "PASS", **fn()})
        except (ValueError, KeyError, OSError, subprocess.TimeoutExpired) as e:
            cases.append({"name": name, "result": "FAIL", "reason": str(e)})

    with tempfile.TemporaryDirectory(prefix="ferrum-mpeg-layers10-") as td:
        path = Path(td) / "audio.mpa"

        def verify(codec, rate, ch, data, silence=False):
            path.write_bytes(data)
            info = json.loads(run([fp, "-v", "error", "-f", "mp3", "-show_packets", "-show_streams", "-select_streams", "a:0", "-of", "json", path]))
            stream = info["streams"][0]
            require(stream["codec_name"] == codec and int(stream["sample_rate"]) == rate and stream["channels"] == ch, "oracle stream identity")
            tb = Fraction(stream["time_base"])
            expected, pts = [], 0
            for packet in info["packets"]:
                samples = Fraction(int(packet["duration"])) * tb * rate
                require(samples.denominator == 1, "oracle duration ticks")
                expected.append([int(packet["size"]), rate, ch, int(samples), pts, int(samples)])
                pts += int(samples)
            require(len(expected) >= 5 and sum(r[0] for r in expected) == len(data), "oracle coverage/extent")
            if silence:
                pcm = run([ff, *opts, "-f", "mp3", "-i", path, "-c:a", "pcm_s16le", "-f", "s16le", "pipe:1"])
                require(len(pcm) == pts * ch * 2 and not any(pcm), "Layer I authored silence must really decode")
            for step in (1, 3, 17, 127, 4096, 65536):
                actual = [list(map(int, x.split())) for x in run([fm, codec + "-parse", step], data).decode().splitlines()]
                require(actual == expected, f"frame boundaries/timeline differ at chunk {step}")
            run([fm, codec + "-parse"], data[:-1], fail=True)
            run([fm, ("mp2" if codec == "mp1" else "mp1") + "-parse"], data, fail=True)
            return {"rate": rate, "channels": ch, "packets": len(expected), "samples": pts,
                    "chunk_sizes": [1, 3, 17, 127, 4096, 65536], "rejections": 2, "input_sha256": sha(data)}

        # Actual Layer I silence: all subband bit-allocation fields are zero.
        # Alternate padding slots; no CRC, no scalefactor/sample bits, no tags.
        for rate, ri, ch, version, kbps_index, kbps in [(48000, 1, 2, 3, 4, 128),
                (44100, 0, 1, 3, 4, 128), (24000, 1, 2, 2, 4, 64), (16000, 2, 1, 2, 4, 64)]:
            def layer1(rate=rate, ri=ri, ch=ch, version=version, kbps_index=kbps_index, kbps=kbps):
                pieces = []
                for i in range(12):
                    pad = i % 2
                    h = bytes([255, 0xe7 | (version << 3), (kbps_index << 4) | (ri << 2) | (pad << 1), 0xc0 if ch == 1 else 0])
                    length = (12 * kbps * 1000 // rate + pad) * 4
                    pieces.append(h + bytes(length - 4))
                return verify("mp1", rate, ch, b"".join(pieces), True)
            record(f"mp1:{rate}:{ch}", layer1)

        # Real encoded nonzero Layer II signal; FFmpeg generates and probes it.
        for rate, ch, kbps in [(44100, 2, 192), (48000, 1, 96), (32000, 2, 384), (24000, 1, 64), (16000, 2, 128)]:
            def layer2(rate=rate, ch=ch, kbps=kbps):
                pcm = b"".join(struct.pack("<h", round(14000 * math.sin(i * (0.03 + c * 0.02))))
                               for i in range(1152 * 13) for c in range(ch))
                data = run([ff, *opts, "-f", "s16le", "-ar", rate, "-ac", ch, "-i", "pipe:0",
                            "-c:a", "mp2", "-b:a", str(kbps) + "k", "-f", "mp2", "pipe:1"], pcm)
                return verify("mp2", rate, ch, data)
            record(f"mp2:{rate}:{ch}:{kbps}", layer2)

    print(json.dumps({"scope": "Wave10 aligned fixed MPEG audio Layer I/II parsing only",
        "binary_sha256": pins, "cases": cases, "passed": sum(c["result"] == "PASS" for c in cases),
        "total": len(cases)}, indent=2))
    return 0 if all(c["result"] == "PASS" for c in cases) else 1


if __name__ == "__main__":
    sys.exit(main())
