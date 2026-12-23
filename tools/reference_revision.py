#!/usr/bin/env python3
"""Offline 9.1 signed-release content correlation against an already fetched local tag.

Use the reference_fetch lock as an input, never as an output. Report only
the local commit whose blobs were compared, not independent tag-signature
verification, a Git-history proof, an inventory freeze or build qualification.
"""
import argparse
from contextlib import contextmanager
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tarfile
import tempfile
import threading

if __package__:
    from . import reference_fetch as rf
else:
    import reference_fetch as rf

ARCHIVE_SHA256 = "1a4d394ae63d190a526cd052eb4415c156b5c5e2df37efab41a7de0b8fde2433"
TAG = "refs/tags/n9.1"
OID = re.compile(rb"[0-9a-f]{40}")
# Exact version-specific missing files, not a wildcard for arbitrary dotfiles.
EXCLUSIONS = frozenset({".gitattributes", ".gitignore"} | {
    p + "/.gitignore" for p in (
        "doc doc/doxy doc/examples ffbuild fftools/resources libavcodec libavcodec/tests "
        "libavdevice libavdevice/tests libavfilter libavfilter/opencl libavfilter/tests "
        "libavfilter/vulkan libavformat libavformat/tests libavutil libavutil/tests "
        "libswresample/tests libswscale libswscale/aarch64 libswscale/tests tests "
        "tests/api tests/checkasm tools"
    ).split()
})


@contextmanager
def git(repo, args, stdin=None):
    # No remotes, on-demand object retrieval, replace refs, user configuration
    # or inherited Git redirection variables. Read plumbing only; no checkout.
    env = {"PATH": os.defpath, "LC_ALL": "C", "GIT_CONFIG_NOSYSTEM": "1",
           "GIT_CONFIG_GLOBAL": os.devnull, "GIT_ALLOW_PROTOCOL": "",
           "GIT_NO_LAZY_FETCH": "1", "GIT_OPTIONAL_LOCKS": "0", "GIT_TERMINAL_PROMPT": "0"}
    cmd = ["git", "--no-replace-objects", "-C", str(repo), *args]
    with subprocess.Popen(cmd, stdin=stdin if stdin is not None else subprocess.DEVNULL,
                          stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, env=env) as proc:
        timer = threading.Timer(120, proc.kill)
        timer.daemon = True
        timer.start()
        try:
            yield proc.stdout
            if proc.wait(timeout=10) != 0:
                raise ValueError("local Git object query failed")
        finally:
            timer.cancel()
            if proc.poll() is None:
                proc.kill()


def read_git(repo, args, cap):
    with git(repo, args) as out:
        buf = out.read(cap + 1)
        if len(buf) > cap:
            raise ValueError("Git output exceeds limit")
    return buf


def resolve_oid(repo, ref):
    oid = read_git(repo, ["rev-parse", "--verify", ref], 128).strip()
    if not OID.fullmatch(oid):
        raise ValueError("invalid or absent local Git object")
    return oid.decode("ascii")


def tree_files(repo, tree):
    buf = read_git(repo, ["ls-tree", "-rlz", tree], 32 << 20)
    rows = buf.split(b"\0")
    if rows[-1] or len(rows) - 1 > rf.MAX_MEMBERS:
        raise ValueError("bad or oversized Git tree listing")
    files = {}
    total = 0
    for row in rows[:-1]:
        fields, raw = row.split(b"\t", 1)
        mode, kind, oid, size_s = fields.split()
        name = raw.decode("utf-8")
        if (len(raw) > 1024 or any(p in {"", ".", ".."} for p in name.split("/"))
                or any(c < 32 or c == 127 for c in raw) or "\\" in name
                or name in files or mode not in {b"100644", b"100755"} or kind != b"blob"
                or not OID.fullmatch(oid) or not re.fullmatch(rb"[0-9]{1,10}", size_s)):
            raise ValueError("unexpected Git path, file mode or object")
        size = int(size_s)
        total += size
        if size > rf.MAX_FILE or total > rf.MAX_TAR:
            raise ValueError("Git blob size limit")
        files[name] = (oid, size, mode)
    return files


def correlate(repo, archive_tar, root):
    # Peel from one captured tag object, not multiple reads of a moving ref.
    tag = resolve_oid(repo, TAG + "^{tag}")
    commit = resolve_oid(repo, tag + "^{commit}")
    tree = resolve_oid(repo, commit + "^{tree}")
    files = tree_files(repo, tree)
    # Caller extracted this exact TAR once into a private tree with rf's size,
    # member-type and pathname checks. Use archive execute bits, not extracted
    # ones (rf intentionally strips them).
    with tarfile.open(archive_tar, "r:") as tf:
        modes = {m.name.split("/", 1)[1]: bool(m.mode & 0o111) for m in tf if m.isreg()}
    if files.keys() - modes.keys() != EXCLUSIONS or modes.keys() - files.keys() != {"FF_VERSION"}:
        raise ValueError("unexpected archive/tag membership difference")
    if (modes["FF_VERSION"] or (root / "FF_VERSION").stat().st_size != 4
            or (root / "FF_VERSION").read_bytes() != b"9.1\n"):
        raise ValueError("unexpected release-generated FF_VERSION")
    if any(files[n][2] != b"100644" for n in EXCLUSIONS):
        raise ValueError("unexpected mode on archive exclusions")
    names = sorted(files.keys() & modes.keys())
    manifest = hashlib.sha256()
    # Feed IDs via a temporary file; piping both directions can deadlock on
    # large trees. Consume raw objects (never execute filters/textconv).
    with tempfile.TemporaryFile() as requests:
        for name in names:
            requests.write(files[name][0] + b"\n")
        requests.seek(0)
        with git(repo, ["cat-file", "--batch"], stdin=requests) as blobs:
            for name in names:
                oid, size, mode = files[name]
                expected = oid + b" blob " + str(size).encode() + b"\n"
                path = root / name
                if (blobs.readline(128) != expected or path.stat().st_size != size
                        or modes[name] != (mode == b"100755")):
                    raise ValueError("blob header, size or mode mismatch: " + name)
                digest = hashlib.sha256()
                with path.open("rb") as src:
                    left = size
                    while left:
                        n = min(left, rf.CHUNK)
                        block = blobs.read(n)
                        if len(block) != n or block != src.read(n):
                            raise ValueError("blob content mismatch: " + name)
                        digest.update(block)
                        left -= n
                if blobs.read(1) != b"\n":
                    raise ValueError("malformed Git batch output")
                manifest.update(name.encode() + b"\0" + mode + b"\0" + digest.digest())
            if blobs.read(1):
                raise ValueError("unexpected extra Git output")
    return {"scope": "signed_archive_vs_local_tag_blob_contents_and_execute_bits",
            "release": rf.RELEASE, "tag": TAG, "tag_object": tag, "commit": commit,
            "tree": tree, "matching_files": len(names), "git_only": sorted(EXCLUSIONS),
            "archive_only": ["FF_VERSION"], "manifest_path_mode_sha256": manifest.hexdigest(),
            "tag_signature_verified": False, "inventory_locked": False}


def verify(archive, lock, repo):
    with tempfile.TemporaryDirectory(prefix="fm-r00-revision-") as tmp:
        stage = Path(tmp)
        lock_sha = rf.copy_input(lock, stage / "lock.json", 64 << 10)
        record = json.loads((stage / "lock.json").read_bytes())
        expected = {"schema_version": 1, "status": "SOURCE_VERIFIED", "release": rf.RELEASE,
                    "primary_fingerprint": rf.PIN, "source_sha256": ARCHIVE_SHA256,
                    "archive_url": rf.ORIGIN + "releases/" + rf.ARCHIVE}
        if not isinstance(record, dict) or any(record.get(k) != v for k, v in expected.items()):
            raise ValueError("lock does not name the authenticated 9.1 archive")
        sha = rf.copy_input(archive, stage / rf.ARCHIVE, rf.MAX_ARCHIVE)
        if sha != record["source_sha256"]:
            raise ValueError("archive does not match verified source lock")
        tar = stage / "source.tar"
        rf.unpack_xz(stage / rf.ARCHIVE, tar)
        rf.extract_signed(tar, stage / "extracted")
        result = correlate(repo.resolve(strict=True), tar, stage / "extracted" / rf.ROOT)
        return {**result, "source_sha256": sha, "source_lock_sha256": lock_sha}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("archive", "lock", "repo"):
        parser.add_argument("--" + name, type=Path, required=True)
    args = parser.parse_args()
    try:
        result = verify(args.archive, args.lock, args.repo)
    except (ValueError, OSError, tarfile.TarError, rf.lzma.LZMAError, subprocess.SubprocessError) as err:
        print("revision rejected:", err, file=sys.stderr)
        return 1
    print(json.dumps(result, indent=2))
    return 0


if __name__ == "__main__":
    sys.exit(main())
