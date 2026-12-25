"""Offline vendoring/patch integrity check. From any cwd: python3 .../verify.py."""
from hashlib import sha256
import json
import difflib
import re
from pathlib import Path
import tomllib
from verify_wave68_aac_patch import verify_wave68_aac
from verify_wave74_dolby_patch import replay_verify_wave74
from verify_wave71_aacenc_patch import verify_wave71_aacenc
from verify_wave80_dts_patch import verify_wave80_dts
from verify_wave81_sbc_patch import verify_wave81_sbc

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
    ffv147 = json.loads((base / "wave47-ffv1-patch.json").read_text())
    must(ffv147["prior_strict_diff_sha256"] == ffv146["strict_diff_sha256"], "FFV1 Wave47 predecessor diff")
    must(h(root/"patches/codec_ffv1.strict.diff") == ffv147["strict_diff_sha256"], "FFV1 Wave47 replay diff")
    receipts=[ffv1,ffv143,ffv144,ffv145,ffv146,ffv147]
    must(all(r["archive_sha256"]==receipts[0]["archive_sha256"] for r in receipts) and receipts[0]["archive_sha256"] == next(r["registry_archive_sha256"] for r in packages if r["name"]=="codec_ffv1" and r["version"]=="0.1.0"), "FFV1 Wave47 pristine provenance")
    for previous,current in zip(receipts,receipts[1:]):
        must(previous["strict_diff_sha256"] == current["prior_strict_diff_sha256"], "FFV1 predecessor diff chain")
        for f in current["changed_files"]:
            old=next(x for x in previous["changed_files"] if x["path"]==f["path"])
            must(old["sha256"] == f["prior_sha256"] and old["pristine_sha256"] == f["pristine_sha256"], "FFV1 predecessor file receipt")
    for f in ffv147["changed_files"]:
        must(h(root/"patches/codec_ffv1"/f["path"]) == f["sha256"] and h(root/"vendor/codec_ffv1-0.1.0"/f["path"]) == f["pristine_sha256"], "FFV1 Wave47 file receipt")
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
    mp3 = json.loads((base / "wave63-mp3-patch.json").read_text())
    must(mp3["prior_lock_sha256"] == wave38["lock_sha256"], "Wave63 previous lock digest differs")
    wave65 = json.loads((base / "wave65-vendor.json").read_text())
    current_lock = verify_wave80_dts(root,base,packages,verify_wave81_sbc(root,base,packages))
    predecessor_lock_sha256 = sha256(current_lock.encode()).hexdigest()
    must(sha256(current_lock.encode()).hexdigest() == wave65["lock_sha256"], "Wave65 current lock digest")
    block = wave65["added_lock_block"]
    edge = wave65["added_root_dependency_line"]
    dirac_row = next(r for r in packages if (r["name"],r["version"]) == ("oxideav-dirac","0.0.9"))
    must(dirac_row["locked_registry"] and tomllib.loads(block)["package"] == [{"name":"oxideav-dirac","version":"0.0.9","source":"registry+https://github.com/rust-lang/crates.io-index","checksum":dirac_row["registry_archive_sha256"],"dependencies":["oxideav-core"]}], "Wave65 exact new registry row")
    must(edge == ' "oxideav-dirac",\n' and current_lock.count(block) == current_lock.count(edge) == 1, "Wave65 exact one new row and root edge")
    wave64_lock = current_lock.replace(block, "", 1).replace(edge, "", 1)
    must(sha256(wave64_lock.encode()).hexdigest() == wave65["prior_lock_sha256"] == mp3["lock_sha256"], "Wave65 prior lock exact reverse delta")
    official = json.loads((base / "wave65-official-index.json").read_text())
    must((official["name"],official["vers"],official["cksum"],official["yanked"]) == ("oxideav-dirac","0.0.9",dirac_row["registry_archive_sha256"],False), "Wave65 official index pin")
    must(tomllib.loads((root / "Cargo.toml").read_text())["dependencies"]["oxideav-dirac"] == {"version":"=0.0.9","default-features":False}, "Wave65 exact root dependency pin")
    must((mp3["name"], mp3["version"], mp3["package_path"]) == ("rusty_mp3", "1.7.0", "patches/rusty_mp3"), "Wave63 package identity")
    row = next(r for r in packages if (r["name"], r["version"]) == (mp3["name"], mp3["version"]))
    must(not row["locked_registry"] and mp3["archive_sha256"] == row["registry_archive_sha256"] and mp3["vendor_manifest_sha256"] == row["vendor_manifest_sha256"], "Wave63 pristine provenance")
    # Prove the only lock-byte change was the removal of this exact registry
    # source/checksum pair; the earlier lock digest binds every other byte.
    fields = mp3["removed_lock_fields"]
    must(fields == {"source":"registry+https://github.com/rust-lang/crates.io-index", "checksum":mp3["archive_sha256"]}, "Wave63 lock fields")
    lock_text = wave64_lock
    local_row = 'name = "rusty_mp3"\nversion = "1.7.0"\n'
    reg_row = local_row + f'source = "{fields["source"]}"\nchecksum = "{fields["checksum"]}"\n'
    must(lock_text.count(local_row) == 1 and sha256(lock_text.replace(local_row, reg_row).encode()).hexdigest() == mp3["prior_lock_sha256"], "Wave63 exact registry-to-local lock delta")
    must(tomllib.loads((root / "Cargo.toml").read_text())["patch"]["crates-io"]["rusty_mp3"] == {"path":mp3["package_path"]}, "Wave63 Cargo patch mapping")
    vendor = root / "vendor" / "rusty_mp3-1.7.0"
    patched = root / mp3["package_path"]
    changed = mp3["changed_files"]
    must([f["path"] for f in changed] == ["src/lib.rs"], "Wave63 changed paths")
    f = changed[0]
    must(h(vendor / f["path"]) == f["pristine_sha256"] and h(patched / f["path"]) == f["sha256"], "Wave63 changed file receipt")
    exact_diff = "".join(difflib.unified_diff((vendor/f["path"]).read_text().splitlines(keepends=True),
                   (patched/f["path"]).read_text().splitlines(keepends=True),
                   fromfile="a/src/lib.rs", tofile="b/src/lib.rs")).encode()
    diff_path = root / "patches" / "rusty_mp3.strict.diff"
    must(diff_path.read_bytes() == exact_diff and h(diff_path) == mp3["strict_diff_sha256"], "Wave63 exact pristine diff")
    vendor_src = {f.relative_to(vendor).as_posix() for f in (vendor/"src").rglob("*") if f.is_file()}
    patch_src = {f.relative_to(patched).as_posix() for f in (patched/"src").rglob("*") if f.is_file()}
    must(vendor_src == patch_src, "Wave63 pristine source inventory")
    for path in patch_src - {"src/lib.rs"}:
        must(h(vendor/path) == h(patched/path), "Wave63 unexpected source change " + path)
    for path in ("Cargo.toml", "Cargo.toml.orig", "LICENSE", "LICENSE-libm.txt", "README.md", "UNSAFE.md"):
        must(h(vendor/path) == h(patched/path), "Wave63 unexpected upstream metadata change " + path)
    dolby = json.loads((base / "wave64-dolby-patch.json").read_text())
    must(dolby["prior_lock_sha256"] == mp3["lock_sha256"] == dolby["lock_sha256"] == sha256(wave64_lock.encode()).hexdigest(), "Wave64 unchanged dependency lock")
    must((dolby["name"],dolby["version"]) == ("oxideav-ac3","0.0.11"), "Wave64 Dolby identity")
    row = next(r for r in packages if (r["name"],r["version"]) == ("oxideav-ac3","0.0.11"))
    must(not row["locked_registry"] and (row["registry_archive_sha256"], row["vendor_manifest_sha256"]) == (dolby["archive_sha256"],dolby["vendor_manifest_sha256"]), "Wave64 Dolby pristine admission")
    vendor = root/"vendor"/"oxideav-ac3-0.0.11"
    dolby_previous=replay_verify_wave74(root,base,packages,predecessor_lock_sha256)
    patched = Path(dolby_previous.name)
    changed = dolby["changed_files"]
    must([f["path"] for f in changed] == ["src/encoder.rs","src/eac3/encoder.rs"], "Wave64 Dolby changed paths")
    old_diff = base/"wave60-oxideav-ac3.strict.diff"
    must(h(old_diff) == dolby["prior_strict_diff_sha256"], "Wave64 Dolby predecessor patch digest")
    # Replay the archived single-file Wave60 patch exactly (no line-offset or
    # context fuzz). The previous file SHA must be reproduced from the pristine file.
    original = (vendor/"src/encoder.rs").read_text().splitlines(keepends=True)
    lines = old_diff.read_text().splitlines(keepends=True)
    must(lines[:2] == ["--- a/src/encoder.rs\n","+++ b/src/encoder.rs\n"], "Wave60 Dolby predecessor file")
    pos=0; replay=[]
    for line in lines[2:]:
        if line.startswith("@@"):
            match=re.match(r"^@@ -(\d+)(?:,\d+)? \+\d+(?:,\d+)? @@",line)
            must(match is not None, "Wave60 Dolby predecessor hunk")
            start=int(match.group(1))-1
            must(start>=pos, "Wave60 Dolby predecessor hunk order")
            replay.extend(original[pos:start]);pos=start
        elif line.startswith((" ","-")):
            must(pos<len(original) and original[pos]==line[1:], "Wave60 Dolby predecessor context")
            if line[0]==" ":replay.append(line[1:])
            pos+=1
        elif line.startswith("+"):replay.append(line[1:])
        else:must(False,"Wave60 Dolby predecessor unexpected diff line")
    replay.extend(original[pos:])
    must(sha256("".join(replay).encode()).hexdigest()==changed[0]["prior_sha256"] and changed[1]["prior_sha256"]==changed[1]["pristine_sha256"], "Wave64 Dolby predecessor file receipt")
    exact_diffs=[]
    for f in changed:
        path=f["path"]
        must(h(vendor/path)==f["pristine_sha256"] and h(patched/path)==f["sha256"], "Wave64 Dolby changed file receipt")
        exact_diffs.extend(difflib.unified_diff((vendor/path).read_text().splitlines(keepends=True),(patched/path).read_text().splitlines(keepends=True),fromfile="a/"+path,tofile="b/"+path))
    diff_path=base/"wave64-oxideav-ac3.strict.diff"
    must(diff_path.read_bytes()=="".join(exact_diffs).encode() and h(diff_path)==dolby["strict_diff_sha256"], "Wave64 Dolby exact pristine diff")
    vendor_src={f.relative_to(vendor).as_posix() for f in (vendor/"src").rglob("*") if f.is_file()}
    patch_src={f.relative_to(patched).as_posix() for f in (patched/"src").rglob("*") if f.is_file()}
    must(vendor_src == patch_src,"Wave64 Dolby pristine source inventory")
    for path in patch_src - {f["path"] for f in changed}:
        must(h(vendor/path)==h(patched/path),"Wave64 unexpected Dolby source change "+path)
    dolby_previous.cleanup()
    verify_wave68_aac(root, base, packages, dolby["lock_sha256"], wave65["lock_sha256"], predecessor_lock_sha256)
    verify_wave71_aacenc(root, base, packages, predecessor_lock_sha256)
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
    admission = {"new_registry_packages": wave08["new_registry_packages"] + wave09["new_registry_packages"] + wave10["new_registry_packages"] + wave11["new_registry_packages"] + wave12["new_registry_packages"] + wave13["new_registry_packages"] + wave14["new_registry_packages"] + wave26["new_registry_packages"] + wave27["new_registry_packages"] + wave28["new_registry_packages"] + wave29["new_registry_packages"] + wave31["new_registry_packages"] + wave32["new_registry_packages"] + wave33["new_registry_packages"] + wave38["new_registry_packages"] + wave65["new_registry_packages"],
                 "omissions": wave08["omissions"] + wave09["omissions"] + wave10["omissions"] + wave11["omissions"] + wave12["omissions"] + wave13["omissions"] + wave14["omissions"] + wave26["omissions"] + wave27["omissions"] + wave28["omissions"] + wave29["omissions"] + wave31["omissions"] + wave32["omissions"] + wave33["omissions"] + wave38["omissions"] + wave65["omissions"]}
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
    print(f"Verified {len(live)} locked registry packages, 14 pristine upstreams (AAC decode, WebP, Opus, HEVC, AAC encode, AV1 decode, FFV1, AC3, JPEG, AVC decode, MP3, DTS, nanoaudio core, SBC), registry extras, "
          f"local patch and {len(omitted)} declared non-product exclusions.")

if __name__ == "__main__":
    verify()
