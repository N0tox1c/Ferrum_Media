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
    ffv1 = json.loads((base / "wave41-ffv1-patch.json").read_text())
    must(ffv1["prior_strict_diff_sha256"] == "406a4d04c72f4b2bc0b63c596845f180ceedd3e258d1a0b596cb2b44595b178d", "FFV1 Wave41 predecessor")
    ffv143 = json.loads((base / "wave43-ffv1-patch.json").read_text())
    must(ffv143["prior_strict_diff_sha256"] == ffv1["strict_diff_sha256"], "FFV1 Wave43 predecessor diff")
    ffv144 = json.loads((base / "wave44-ffv1-patch.json").read_text())
    must(ffv144["prior_strict_diff_sha256"] == ffv143["strict_diff_sha256"], "FFV1 Wave44 predecessor diff")
    ffv145 = json.loads((base / "wave45-ffv1-patch.json").read_text())
    must(ffv145["prior_strict_diff_sha256"] == ffv144["strict_diff_sha256"], "FFV1 Wave45 predecessor diff")
    ffv146 = json.loads((base / "wave46-ffv1-patch.json").read_text())
    must(ffv146["prior_strict_diff_sha256"] == ffv145["strict_diff_sha256"], "FFV1 Wave46 predecessor diff")
    must(h(root/"patches/codec_ffv1.strict.diff") == ffv146["strict_diff_sha256"], "FFV1 Wave46 replay diff")
    must(ffv1["archive_sha256"] == ffv143["archive_sha256"] == ffv144["archive_sha256"] == ffv145["archive_sha256"] == ffv146["archive_sha256"] == next(r["registry_archive_sha256"] for r in packages if r["name"]=="codec_ffv1" and r["version"]=="0.1.0"), "FFV1 Wave46 pristine provenance")
    for f in ffv146["changed_files"]:
        old45 = next(x for x in ffv145["changed_files"] if x["path"] == f["path"])
        old = next(x for x in ffv144["changed_files"] if x["path"] == f["path"])
        old43 = next(x for x in ffv143["changed_files"] if x["path"] == f["path"])
        orig = next(x for x in ffv1["changed_files"] if x["path"] == f["path"])
        must(orig["sha256"] == old43["prior_sha256"] and old43["sha256"] == old["prior_sha256"] and old["sha256"] == old45["prior_sha256"] and old45["sha256"] == f["prior_sha256"] and orig["pristine_sha256"] == old43["pristine_sha256"] == old["pristine_sha256"] == old45["pristine_sha256"] == f["pristine_sha256"], "FFV1 Wave46 predecessor file receipt")
        must(h(root/"patches/codec_ffv1"/f["path"]) == f["sha256"] and h(root/"vendor/codec_ffv1-0.1.0"/f["path"]) == f["pristine_sha256"], "FFV1 Wave46 file receipt")
    wave08 = json.loads((base / "wave08-vendor.json").read_text())
    wave09 = json.loads((base / "wave09-vendor.json").read_text())
    wave10 = json.loads((base / "wave10-vendor.json").read_text())
    wave11 = json.loads((base / "wave11-vendor.json").read_text())
    wave12 = json.loads((base / "wave12-vendor.json").read_text())
    wave13 = json.loads((base / "wave13-vendor.json").read_text())
    wave14 = json.loads((base / "wave14-vendor.json").read_text())
    wave21 = json.loads((base / "wave21-patches.json").read_text())
    must(wave21["prior_lock_sha256"] == wave14["lock_sha256"], "wave21 previous lock digest differs")
    wave23 = json.loads((base / "wave23-patches.json").read_text())
    must(wave23["prior_lock_sha256"] == wave21["lock_sha256"] and
         wave23["lock_sha256"] == wave21["lock_sha256"], "wave23 lock digest differs")
    wave26 = json.loads((base / "wave26-vendor.json").read_text())
    must(wave26["prior_lock_sha256"] == wave23["lock_sha256"], "wave26 previous lock digest differs")
    wave27 = json.loads((base / "wave27-vendor.json").read_text())
    must(wave27["prior_lock_sha256"] == wave26["lock_sha256"], "wave27 previous lock digest differs")
    wave28 = json.loads((base / "wave28-vendor.json").read_text())
    must(wave28["prior_lock_sha256"] == wave27["lock_sha256"], "wave28 previous lock digest differs")
    wave29 = json.loads((base / "wave29-vendor.json").read_text())
    must(wave29["prior_lock_sha256"] == wave28["lock_sha256"], "wave29 previous lock digest differs")
    wave31 = json.loads((base / "wave31-vendor.json").read_text())
    must(wave31["prior_lock_sha256"] == wave29["lock_sha256"], "wave31 previous lock digest differs")
    wave32 = json.loads((base / "wave32-vendor.json").read_text())
    must(wave32["prior_lock_sha256"] == wave31["lock_sha256"], "wave32 previous lock digest differs")
    wave33 = json.loads((base / "wave33-vendor.json").read_text())
    must(wave33["prior_lock_sha256"] == wave32["lock_sha256"], "wave33 previous lock digest differs")
    wave38 = json.loads((base / "wave38-vendor.json").read_text())
    must(wave38["prior_lock_sha256"] == wave33["lock_sha256"], "wave38 previous lock digest differs")
    must(h(root / "Cargo.lock") == wave38["lock_sha256"], "wave38 current lock digest differs")
    patch_map = {p["name"]: p for p in wave21["local_patch_admissions"] + wave21["local_patch_updates"]}
    for patch in wave23["local_patch_updates"]:
        old = patch_map.get(patch["name"])
        must(old is not None and old["version"] == patch["version"] and
             old["strict_diff_sha256"] == patch["prior_strict_diff_sha256"],
             patch["name"] + " prior diff chain mismatch")
        patch_map[patch["name"]] = {**old, **patch}
    for patch in patch_map.values():
        row = next((p for p in packages if p["name"] == patch["name"] and p["version"] == patch["version"]), None)
        must(row is not None and not row["locked_registry"], patch["name"] + " not a pinned local patch")
        must(h(root / "patches" / (patch["name"] + ".strict.diff")) == patch["strict_diff_sha256"],
             patch["name"] + " strict diff digest")
        if "archive_sha256" in patch:
            must(row["registry_archive_sha256"] == patch["archive_sha256"] and
                 row["vendor_manifest_sha256"] == patch["vendor_manifest_sha256"],
                 patch["name"] + " pristine provenance differs")
    admission = {"new_registry_packages": wave08["new_registry_packages"] + wave09["new_registry_packages"] + wave10["new_registry_packages"] + wave11["new_registry_packages"] + wave12["new_registry_packages"] + wave13["new_registry_packages"] + wave14["new_registry_packages"] + wave26["new_registry_packages"] + wave27["new_registry_packages"] + wave28["new_registry_packages"] + wave29["new_registry_packages"] + wave31["new_registry_packages"] + wave32["new_registry_packages"] + wave33["new_registry_packages"] + wave38["new_registry_packages"],
                 "omissions": wave08["omissions"] + wave09["omissions"] + wave10["omissions"] + wave11["omissions"] + wave12["omissions"] + wave13["omissions"] + wave14["omissions"] + wave26["omissions"] + wave27["omissions"] + wave28["omissions"] + wave29["omissions"] + wave31["omissions"] + wave32["omissions"] + wave33["omissions"] + wave38["omissions"]}
    rows = {r["name"] + "-" + r["version"]: r for r in packages}
    new = {r["package"]: r for r in admission["new_registry_packages"]}
    must(len(new) == len(admission["new_registry_packages"]), "duplicate wave08 package")
    omitted = {(r["package"], r["path"]) for r in admission["omissions"]}
    must(len(omitted) == len(admission["omissions"]), "duplicate omission")
    must(omitted == {(name, p) for name, r in new.items() for p in r["intentional_omissions"]},
         "omission manifest differs")
    for name, r in new.items():
        p = rows[name]
        extra = root / "dependency-provenance" / "registry-extras" / name
        extra_count = sum(f.is_file() for f in extra.rglob("*"))
        must(extra_count == r["shipped_registry_extras"], name + " extras count")
        must(r["archive_sha256"] == p["registry_archive_sha256"], name + " archive digest")
        must(r["shipped_vendor_manifest_sha256"] == p["vendor_manifest_sha256"], name + " manifest digest")
        must(p["verified_vendor_files"] + extra_count + len(r["intentional_omissions"])
             == r["published_members_verified"], name + " archive member coverage")
        if not r["intentional_omissions"] and r["canonical_cargo_vendor_manifest_sha256"] is not None:
            must(r["canonical_cargo_vendor_manifest_sha256"] == r["shipped_vendor_manifest_sha256"],
                 name + " unnecessary repack")
        for path in r["intentional_omissions"]:
            must(not (root / "vendor" / name / path).exists() and not (extra / path).exists(),
                 name + " excluded file present")
    print(f"Verified {len(live)} locked registry packages, 10 pristine upstreams (AAC decode, WebP, Opus, HEVC, AAC encode, AV1 decode, FFV1, AC3, JPEG, AVC decode), registry extras, "
          f"local patch and {len(omitted)} declared non-product exclusions.")

if __name__ == "__main__":
    verify()
