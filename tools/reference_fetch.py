#!/usr/bin/env python3
"""Verify the FFmpeg reference release offline; never execute downloaded code."""
import argparse
import hashlib
import json
import lzma
import os
from pathlib import Path, PurePosixPath
import shutil
import stat
import subprocess
import sys
import tarfile
import tempfile

RELEASE = "9.1"
ROOT = "ffmpeg-" + RELEASE
ARCHIVE = ROOT + ".tar.xz"
SIGNATURE = ARCHIVE + ".asc"
KEY = "ffmpeg-devel.asc"
ORIGIN = "https://ffmpeg.org/"
PIN = "FCF986EA15E6E293A5644F10B4322F04D67658D8"
MAX_ARCHIVE = 96 << 20
MAX_TAR = 1 << 30
MAX_FILE = 64 << 20
MAX_MEMBERS = 100000
CHUNK = 1 << 20


class Rejected(ValueError):
    pass


def copy_input(src, dst, limit):
    """Snapshot exact bytes once, into a private directory. No devices or links."""
    fd = os.open(src, os.O_RDONLY | os.O_NONBLOCK | os.O_NOFOLLOW)
    with os.fdopen(fd, "rb") as inp:
        st = os.fstat(inp.fileno())
        if not stat.S_ISREG(st.st_mode) or not 0 < st.st_size <= limit:
            raise Rejected(f"invalid input type or size: {src.name}")
        total = 0
        digest = hashlib.sha256()
        with dst.open("xb") as out:
            while block := inp.read(CHUNK):
                total += len(block)
                if total > limit:
                    raise Rejected("input byte limit")
                out.write(block)
                digest.update(block)
        if total != st.st_size:
            raise Rejected("input size changed while reading")
        return digest.hexdigest()


def signer_from_status(result):
    events = [line.split()[1:] for line in result.stdout.splitlines()
              if line.startswith("[GNUPG:] ")]
    errors = {"BADSIG", "ERRSIG", "EXPSIG", "EXPKEYSIG", "REVKEYSIG", "NO_PUBKEY",
              "KEYREVOKED", "KEYEXPIRED", "SIGEXPIRED", "FAILURE"}
    valid = [e for e in events if e and e[0] == "VALIDSIG"]
    if (result.returncode or any(e and e[0] in errors for e in events)
            or len(valid) != 1):
        raise Rejected("detached signature not accepted")
    e = valid[0]
    # VALIDSIG fingerprint date time expiry version reserved pk hash class [primary fpr]
    if len(e) not in (10, 11) or e[9] != "00" or e[8] not in {"8", "9", "10", "11"}:
        raise Rejected("signature must cover binary data using SHA-2")
    if (e[10] if len(e) == 11 else e[1]) != PIN:
        raise Rejected("unexpected release signer")
    return e[1]


def verify_private(stage):
    home = stage / "gnupg"
    home.mkdir(mode=0o700)
    gpg = ["gpg", "--no-options", "--homedir", str(home), "--batch", "--no-tty",
           "--no-auto-key-retrieve", "--no-autostart", "--disable-dirmngr"]
    def run(args):
        return subprocess.run(gpg + args, capture_output=True, timeout=90, text=True,
                              errors="replace", env={**os.environ, "LC_ALL": "C"})
    listed = run(["--with-colons", "--import-options", "show-only", "--import", str(stage / KEY)])
    primaries = []
    waiting = False
    for line in listed.stdout.splitlines():
        fields = line.split(":")
        if fields[0] in {"pub", "sec", "sub", "ssb"}:
            if fields[0] in {"sec", "ssb"}:
                raise Rejected("private key material rejected")
            waiting = fields[0] == "pub"
        elif fields[0] == "fpr" and waiting:
            primaries.append(fields[9])
            waiting = False
    if listed.returncode or primaries != [PIN]:
        raise Rejected("public key does not match pinned FFmpeg primary fingerprint")
    # The input was snapshotted once and its only primary was checked above.
    # A public keyring can be used directly, without key import (which may
    # contact a secret-key agent even when importing only public packets).
    keyring = home / "pinned-release.gpg"
    converted = run(["--dearmor", "--output", str(keyring), str(stage / KEY)])
    if converted.returncode or not keyring.is_file() or not keyring.stat().st_size:
        raise Rejected("failed to decode pinned public key")
    result = run(["--no-default-keyring", "--keyring", str(keyring), "--status-fd=1",
                  "--verify", str(stage / SIGNATURE), str(stage / ARCHIVE)])
    return signer_from_status(result)


def unpack_xz(src, dst):
    decoder = lzma.LZMADecompressor(format=lzma.FORMAT_XZ, memlimit=256 << 20)
    total = 0
    with src.open("rb") as inp, dst.open("xb") as out:
        while not decoder.eof:
            data = inp.read(CHUNK) if decoder.needs_input else b""
            if not data and decoder.needs_input:
                raise Rejected("truncated XZ archive")
            block = decoder.decompress(data, max_length=CHUNK)
            total += len(block)
            if total > MAX_TAR:
                raise Rejected("unpacked TAR exceeds limit")
            out.write(block)
        if decoder.unused_data or inp.read(1):
            raise Rejected("unexpected trailing data")


def extract_signed(tarpath, dest):
    """Allow only private directories and plain files under a single fixed root."""
    seen = set()
    total = 0
    with tarfile.open(tarpath, "r:") as tf:
        for member in tf:
            name = member.name
            parts = name.split("/")
            if (parts[0] != ROOT or any(p in {"", ".", ".."} for p in parts)
                    or "\\" in name or ":" in name or len(name.encode()) > 1024
                    or any(ord(c) < 32 for c in name) or len(parts) > 40
                    or name in seen or len(seen) >= MAX_MEMBERS):
                raise Rejected("unsafe or duplicate archive path")
            seen.add(name)
            path = dest.joinpath(*PurePosixPath(name).parts)
            if member.isdir() and member.size == 0:
                path.mkdir(parents=True, exist_ok=True)
            elif (member.type in {tarfile.REGTYPE, tarfile.AREGTYPE} and not member.sparse
                  and 0 <= member.size <= MAX_FILE):
                total += member.size
                if total > MAX_TAR:
                    raise Rejected("extracted size exceeds limit")
                path.parent.mkdir(parents=True, exist_ok=True)
                with tf.extractfile(member) as inp, path.open("xb") as out:
                    shutil.copyfileobj(inp, out, CHUNK)
                if path.stat().st_size != member.size:
                    raise Rejected("truncated archive member")
            else:
                raise Rejected("unsupported archive member type or size")
    # The signed upstream 9.1 archive contains RELEASE, not VERSION. This is
    # only a label check inside an authenticated, fixed-root release tarball,
    # never sufficient provenance for a working tree or a Git revision.
    for label in ("RELEASE", "VERSION"):
        version = dest / ROOT / label
        if label == "VERSION" and not version.exists():
            continue
        if not version.is_file() or version.stat().st_size > 32 or version.read_bytes().strip() != RELEASE.encode():
            raise Rejected("signed tarball is not the selected release")
    if not (dest / ROOT / "configure").is_file() or not (dest / ROOT / "libavcodec/Makefile").is_file():
        raise Rejected("not an FFmpeg source tree")


def materialize(inputs, out):
    if out.exists() or out.is_symlink() or not out.parent.is_dir():
        raise Rejected("choose an unused output path under an existing private directory")
    with tempfile.TemporaryDirectory(prefix=".r00-stage-", dir=out.parent) as tmp:
        stage = Path(tmp).resolve()
        sha = {n: copy_input(inputs / n, stage / n, cap) for n, cap in
               [(ARCHIVE, MAX_ARCHIVE), (SIGNATURE, 1 << 20), (KEY, 1 << 20)]}
        signer = verify_private(stage)
        tarpath = stage / "source.tar"
        unpack_xz(stage / ARCHIVE, tarpath)
        result = stage / "result"
        result.mkdir(mode=0o700)
        extract_signed(tarpath, result)
        record = {"schema_version": 1, "release": RELEASE, "status": "SOURCE_VERIFIED",
                  "archive_url": ORIGIN + "releases/" + ARCHIVE,
                  "signature_url": ORIGIN + "releases/" + SIGNATURE, "key_url": ORIGIN + KEY,
                  "primary_fingerprint": PIN, "signing_fingerprint": signer,
                  "source_sha256": sha[ARCHIVE], "signature_sha256": sha[SIGNATURE],
                  "key_sha256": sha[KEY], "git_revision": None, "inventory_locked": False}
        (result / "reference.lock.json").write_text(json.dumps(record, indent=2) + "\n")
        # A nonempty output directory is never overwritten; only one invocation per output.
        if out.exists() or out.is_symlink():
            raise Rejected("output appeared while verifying")
        result.rename(out)


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--inputs", type=Path, required=True, help=f"directory with {ARCHIVE}, {SIGNATURE}, {KEY}")
    parser.add_argument("--out", type=Path, required=True, help="new directory for verified tree and provenance")
    args = parser.parse_args(argv)
    try:
        materialize(args.inputs, args.out)
    except (OSError, ValueError, tarfile.TarError, lzma.LZMAError, subprocess.SubprocessError) as err:
        print(f"reference rejected: {err}", file=sys.stderr)
        return 1
    print(args.out / "reference.lock.json")
    return 0


if __name__ == "__main__":
    sys.exit(main())
