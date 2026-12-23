"""Recheck vendored Wave08 sources against original crates.io .crate files offline.

Usage: python3 verify_wave08_archives.py /path/to/registry/cache/index.crates.io-...
The input is one local directory with the original 72 additional .crate archives.
No new code is executed; tar members are compared, not unpacked.
"""
import argparse
from hashlib import sha256
import json
from pathlib import Path, PurePosixPath
import tarfile

from verify import verify, must

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("archive_dir", type=Path)
    args = parser.parse_args()
    base = Path(__file__).resolve().parent
    verify()
    data = json.loads((base / "wave08-vendor.json").read_text())
    omitted = {(r["package"], r["path"]): r["sha256"] for r in data["omissions"]}
    count = 0
    for row in data["new_registry_packages"]:
        name = row["package"]
        vendor = base.parent / "vendor" / name
        extras = base / "registry-extras" / name
        expected = json.loads((vendor / ".cargo-checksum.json").read_text())["files"].copy()
        for p in extras.rglob("*"):
            if p.is_file():
                rel = p.relative_to(extras).as_posix()
                must(rel not in expected, name + " duplicate shipped path")
                expected[rel] = sha256(p.read_bytes()).hexdigest()
        for rel in row["intentional_omissions"]:
            must(rel not in expected, name + " shipped declared omission")
            expected[rel] = omitted[name, rel]
        path = args.archive_dir / (name + ".crate")
        with path.open("rb") as f:
            digest = sha256()
            for chunk in iter(lambda: f.read(1024 * 1024), b""):
                digest.update(chunk)
            must(digest.hexdigest() == row["archive_sha256"], str(path) + " archive checksum")
            f.seek(0)
            with tarfile.open(fileobj=f, mode="r:gz") as archive:
                seen = set()
                for member in archive:
                    p = PurePosixPath(member.name)
                    must(p.parts and p.parts[0] == name and not p.is_absolute() and ".." not in p.parts,
                         name + " unexpected member path")
                    if member.isdir():
                        continue
                    must(member.isfile(), name + " non-regular member")
                    rel = "/".join(p.parts[1:])
                    must(rel in expected and rel not in seen, name + " unaccounted member: " + rel)
                    source = archive.extractfile(member)
                    must(source is not None, name + " missing contents")
                    with source:
                        actual = sha256()
                        for chunk in iter(lambda: source.read(1024 * 1024), b""):
                            actual.update(chunk)
                    must(actual.hexdigest() == expected[rel], name + " changed member: " + rel)
                    seen.add(rel)
                must(seen == set(expected), name + " missing archive members")
                count += len(seen)
    print(f"Original archives matched: {len(data['new_registry_packages'])} packages; {count} regular files accounted for.")

if __name__ == "__main__":
    main()
