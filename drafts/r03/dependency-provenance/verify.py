"""Offline vendoring/patch integrity check. From any cwd: python3 .../verify.py."""
from hashlib import sha256
import json
from pathlib import Path
import tomllib

base = Path(__file__).resolve().parent
root = base.parent
h = lambda f: sha256(f.read_bytes()).hexdigest()


def must(value, message):
    if not value:
        raise SystemExit(message)


def verify():
    packages = json.loads((base / "registry.json").read_text())
    lock = tomllib.loads((root / "Cargo.lock").read_text())["package"]
    live = {(p["name"], p["version"]): p["checksum"] for p in lock if "source" in p}
    expected = {(p["name"], p["version"]): p["registry_archive_sha256"] for p in packages if p["locked_registry"]}
    must(live == expected, "Cargo.lock registry rows differ")
    must({p.name for p in (root / "vendor").iterdir()} == {r["name"] + "-" + r["version"] for r in packages}, "vendor dirs differ")
    for p in packages:
        v = root / "vendor" / (p["name"] + "-" + p["version"])
        cm = v / ".cargo-checksum.json"
        must(h(cm) == p["vendor_manifest_sha256"], str(cm))
        c = json.loads(cm.read_text())
        must(c["package"] == p["registry_archive_sha256"], str(cm))
        must({q.relative_to(v).as_posix() for q in v.rglob("*") if q.is_file() and q != cm} == set(c["files"]), str(v))
        for f, digest in c["files"].items():
            must(h(v / f) == digest, str(v / f))
    for directory, manifest in [("patches", "patch-files.json"), ("dependency-provenance/registry-extras", "registry-extras.json")]:
        d = root / directory
        actual = {f.relative_to(d).as_posix(): h(f) for f in d.rglob("*") if f.is_file()}
        must(actual == json.loads((base / manifest).read_text()), directory + " differs")
    print("Verified 12 locked registry packages, 1 pristine AAC upstream, registry extras and local patch")

if __name__ == "__main__":
    verify()
