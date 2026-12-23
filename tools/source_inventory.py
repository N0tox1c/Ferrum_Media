#!/usr/bin/env python3
"""Read upstream registration sources (not FFmpeg runtime or a capability matrix)."""
import argparse
import collections
import hashlib
import json
import re
import sys
import tarfile
from pathlib import Path


# family, operation, C type(s), suffix, configure variable
SPECS = {
    "libavcodec/allcodecs.c": [
        ("codec", "decode", "FFCodec|AVCodec", "decoder", "DECODER"),
        ("codec", "encode", "FFCodec|AVCodec", "encoder", "ENCODER")],
    "libavcodec/parsers.c": [("parser", "parse", "FFCodecParser|AVCodecParser", "parser", "PARSER")],
    "libavcodec/bitstream_filters.c": [("bsf", "transform", "FFBitStreamFilter|AVBitStreamFilter", "bsf", "BSF")],
    "libavformat/allformats.c": [
        ("format", "mux", "FFOutputFormat|AVOutputFormat", "muxer", "MUXER"),
        ("format", "demux", "FFInputFormat|AVInputFormat", "demuxer", "DEMUXER")],
    "libavformat/protocols.c": [("protocol", "register", "URLProtocol", "protocol", "PROTOCOL")],
    "libavfilter/allfilters.c": [("filter", "register", "FFFilter|AVFilter", "", "FILTER")],
    "libavdevice/alldevices.c": [
        ("device", "capture", "FFInputFormat|AVInputFormat", "demuxer", "INDEV"),
        ("device", "output", "FFOutputFormat|AVOutputFormat", "muxer", "OUTDEV")],
    "libavcodec/hwaccels.h": [("hw", "codec_acceleration", "FFHWAccel|AVHWAccel", "hwaccel", "HWACCEL")],
}
HW = "libavutil/hwcontext.c"
WANTED = frozenset([*SPECS, HW, "configure", "VERSION", "RELEASE"])
MAX_FILE = 8 * 1024 * 1024
# Independently authenticated upstream release archive. Only this byte identity
# can use RELEASE instead of VERSION. A branch label or caller-computed hash
# of a different archive is not release provenance, nor is either a Git commit.
SIGNED_RELEASE_ARCHIVES = {
    "1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433": ("9.1", b"9.1\n"),
}
TOKEN = re.compile(r"""/\*[\s\S]*?\*/|//[^\n]*|"(?:\\.|[^"\\])*"|'(?:\\.|[^'\\])*'""")
DECL = re.compile(r"extern\s+(?:const\s+)?(?:struct\s+)?(\w+)\s+(ff_[a-zA-Z0-9_]+)\s*;")
SYMBOL = r"[a-zA-Z0-9_]+"
FILTER_NAME = re.compile(r"(?:af|vf|avf|vaf|asrc|vsrc|avsrc|asink|vsink)_(%s)" % SYMBOL)


def digest(data):
    return hashlib.sha256(data).hexdigest()


def read_inputs(path, expected=None):
    """No extraction, shell execution, writes, or following archive links."""
    data = {}
    if path.is_dir():
        if expected is not None:
            raise ValueError("--expected-sha256 requires the release archive, not a directory")
        root = path.resolve()
        for rel in sorted(WANTED):
            f = root / rel
            if f.resolve().is_relative_to(root) and f.is_file():
                if f.stat().st_size > MAX_FILE:
                    raise ValueError("oversized input: " + rel)
                data[rel] = f.read_bytes()
        return data, None, None
    if expected is not None and not re.fullmatch(r"[a-fA-F0-9]{64}", expected):
        raise ValueError("invalid expected sha256")
    with path.open("rb") as stream:
        # Do not decompress a known-mismatching pinned archive. Also hash the
        # actual parse pass below so a concurrent mutation cannot invalidate
        # this fail-fast check.
        if expected is not None:
            precheck = hashlib.sha256()
            for block in iter(lambda: stream.read(1024 * 1024), b""):
                precheck.update(block)
            if precheck.hexdigest() != expected.lower():
                raise ValueError("archive sha256 mismatch")
            stream.seek(0)
        hasher = hashlib.sha256()
        # Bind the pin to the exact bytes that are parsed; do not hash a
        # first pass then reopen/rewind mutable input for a different pass.
        class HashedRead:
            def read(self, size):
                block = stream.read(size)
                hasher.update(block)
                return block
        reader = HashedRead()
        prefix = None
        with tarfile.open(fileobj=reader, mode="r|*") as archive:
            for m in archive:
                names = m.name.split("/")
                if names[0] == ".":
                    names = names[1:]
                if not names or any(x in (".", "..", "") for x in names):
                    continue
                raw = "/".join(names)
                base, rel = ("", raw) if raw in WANTED else (names[0], "/".join(names[1:]))
                if rel not in WANTED:
                    continue
                if rel in data or (prefix is not None and prefix != base):
                    raise ValueError("duplicate or ambiguous registry source: " + rel)
                if not m.isfile() or not 0 <= m.size <= MAX_FILE:
                    raise ValueError("nonregular or oversized registry source: " + rel)
                prefix = base
                data[rel] = archive.extractfile(m).read()
        # tarfile can stop at the end marker with trailing compressed bytes
        # still unread. They are part of the archive identity, too.
        while reader.read(1024 * 1024):
            pass
        observed = hasher.hexdigest()
        if expected is not None and observed != expected.lower():
            raise ValueError("archive sha256 mismatch")
    return data, observed if expected is not None else None, observed


def scan(data, verified_digest=None, observed_digest=None):
    items, issues, coverage, seen = [], [], {}, set()
    hashes = {p: digest(v) for p, v in sorted(data.items())}
    text = {p: v.decode("utf-8") for p, v in data.items()}
    configure = text.get("configure", "")

    def issue(where, why):
        issues.append({"source": where, "reason": why})

    def add(family, operation, name, symbol, path, lineno):
        k = family, operation, symbol
        if k in seen:
            issue(f"{path}:{lineno}", "duplicate declaration: " + symbol)
            return
        seen.add(k)
        items.append({"family": family, "operation": operation, "name": name,
                      "symbol": symbol, "source": f"{path}:{lineno}"})

    def clean(src):
        # Remove comments/literals without changing line numbers or fusing tokens.
        return TOKEN.sub(lambda m: re.sub(r"[^\n]", " ", m.group()), src)

    if not configure:
        issue("configure", "missing registry discovery/generator provenance")
    for path, specs in SPECS.items():
        src = clean(text.get(path, ""))
        if not src:
            issue(path, "missing or empty registry")
        for family, op, types, suffix, var in specs:
            key = family + "." + op
            # Verify that this path actually feeds the corresponding upstream list.
            func = "find_filters_extern" if var == "FILTER" else "find_things_extern"
            if var == "FILTER":
                args = re.escape(path)
            else:
                args = re.escape(suffix) + r"\s+(?:" + types + r")\s+" + re.escape(path)
                if var in ("INDEV", "OUTDEV"):
                    args += r"\s+" + var.lower()
            if not re.search(r"^\s*" + var + r"_LIST=\$\(" + func + r"\s+" + args + r"\)\s*$",
                             configure, re.M):
                issue(path, var + "_LIST source binding missing or unrecognized in configure")
            coverage[key] = {"source": path}
        for n, line in enumerate(src.splitlines(), 1):
            t = line.strip()
            if not t.startswith("extern"):
                # Macros are not full declarations recognized by this scanner.
                if re.match(r"[A-Z][A-Z_0-9]+\s*\(", t) and not t.startswith(("NULL",)):
                    issue(f"{path}:{n}", "unrecognized possible registration macro")
                continue
            d = DECL.fullmatch(t)
            if not d:
                issue(f"{path}:{n}", "unrecognized extern declaration")
                continue
            typ, symbol = d.groups()
            stem = symbol[3:]
            for family, op, types, suffix, var in specs:
                if not re.fullmatch(types, typ):
                    continue
                if suffix and stem.endswith("_" + suffix) and stem[:-(len(suffix)+1)]:
                    name = stem[:-(len(suffix)+1)]
                elif not suffix and (match := FILTER_NAME.fullmatch(stem)):
                    # Preserve prefix: ff_vsink_buffer and ff_vsrc_buffer differ.
                    name = stem
                else:
                    continue
                add(family, op, name, symbol, path, n)
                break
            else:
                issue(f"{path}:{n}", "unrecognized registration type or symbol: " + symbol)

    hwsrc = clean(text.get(HW, ""))
    block = re.search(r"\bhw_table\s*\[\s*\]\s*=\s*\{([^{}]*)\}\s*;", hwsrc)
    coverage["hw.device_context"] = {"source": HW}
    if not block:
        issue(HW, "missing or unfamiliar hw_table initializer")
    else:
        first = hwsrc.count("\n", 0, block.start(1)) + 1
        for n, line in enumerate(block[1].splitlines(), first):
            s = line.strip()
            if not s or re.fullmatch(r"NULL,?", s) or re.match(r"#\s*(if|ifdef|ifndef|elif|else|endif)\b", s):
                continue
            m = re.fullmatch(r"&(ff_hwcontext_type_(\w+))\s*,", s)
            if m:
                add("hw", "device_context", m[2], m[1], HW, n)
            else:
                issue(f"{HW}:{n}", "unrecognized hw_table entry")

    counts = collections.Counter((r["family"], r["operation"]) for r in items)
    for k, v in coverage.items():
        v["observed"] = counts[tuple(k.split("."))]
        if not v["observed"]:
            issue(v["source"], "no recognized entries for " + k)
    for v in coverage.values():
        affected = {s["source"].split(":")[0] for s in issues}
        v["status"] = "incomplete" if v["source"] in affected or "configure" in affected else "scanned"
    version = text.get("VERSION", "").strip()
    release_hint = text.get("RELEASE", "").strip()
    origin = "VERSION" if version else None
    signed = SIGNED_RELEASE_ARCHIVES.get(verified_digest) if verified_digest == observed_digest else None
    if signed is not None:
        release, marker = signed
        if data.get("RELEASE") != marker or ("VERSION" in data and version != release):
            version, origin = "", None
            issue("RELEASE", "missing or inconsistent authenticated release marker")
        else:
            version, origin = release, "authenticated-archive:RELEASE"
    elif not version:
        issue("VERSION", "missing source VERSION; unbound RELEASE hint is insufficient")
    return {"schema_version": 1, "source_version": version or None, "source_version_origin": origin,
            "release_branch_hint": (release_hint or None) if signed is None else None, "source_sha256": verified_digest,
            "observed_archive_sha256": observed_digest, "source_file_sha256": hashes,
            "kind": "static-registration-observations", "complete": False,
            "scan_status": "partial" if issues else "scanned",
            "coverage": coverage, "issues": issues,
            "items": sorted(items, key=lambda x: (x["family"], x["operation"], x["symbol"]))}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, required=True, help="unpacked FFmpeg source tree or release tar archive")
    parser.add_argument("--expected-sha256", help="trusted digest supplied by caller; archive only")
    parser.add_argument("--expect-version", help="reject a mismatch in the resolved exact release marker; e.g. 9.1")
    args = parser.parse_args()
    try:
        data, verified, observed = read_inputs(args.source, args.expected_sha256)
        report = scan(data, verified, observed)
        if args.expect_version is not None and report["source_version"] != args.expect_version:
            raise ValueError("source version mismatch: " + repr(report["source_version"]))
        print(json.dumps(report, indent=2, sort_keys=True))
        return 2 if report["issues"] else 0
    except (OSError, ValueError, tarfile.TarError, EOFError) as err:
        print(f"source_inventory: {err}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    sys.exit(main())
