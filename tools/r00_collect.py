#!/usr/bin/env python3
"""Collect local R00 evidence; never confers release readiness or freezes a denominator."""
import argparse
import hashlib
import json
import lzma
import subprocess
import tarfile
import re
import sys
from pathlib import Path
from types import SimpleNamespace
if __package__:
    from . import reference_fetch, source_inventory, reference_snapshot, reconcile_catalog, evidence_store
else:
    import reference_fetch, source_inventory, reference_snapshot, reconcile_catalog, evidence_store

def digest_file(path, cap=256*1024*1024):
    total=0; h=hashlib.sha256()
    with Path(path).open("rb") as f:
        for chunk in iter(lambda:f.read(1024*1024),b""):
            total+=len(chunk)
            if total>cap: raise ValueError("evidence file byte limit")
            h.update(chunk)
    return h.hexdigest()
def save(path,data):
    with path.open("x",encoding="utf-8") as f:
        json.dump(data,f,sort_keys=True,indent=2);f.write("\n")
def collect(a):
    # Output and all source/binary inputs are chosen by the operator in private,
    # stable, trusted directories. This is intentionally local and offline.
    out=Path(a.output);out.mkdir(mode=0o700,exist_ok=False)
    report=dict(schema_version=1,kind="r00-collection-v1",status="PARTIAL",collection_outcome="BLOCKED",release_authorized=False,inventory_locked=False,stages=[],object_manifests=[])
    src_dir=Path(a.inputs)
    archive=src_dir/reference_fetch.ARCHIVE
    try:
        # Fail before touching any runtime executable if source signature fails.
        reference_fetch.materialize(src_dir,out/"reference")
        lock_path=out/"reference"/"reference.lock.json"
        lock=json.loads(lock_path.read_bytes())
        if lock.get("status")!="SOURCE_VERIFIED":raise ValueError("source signature not verified")
        report["stages"].append(dict(name="source",status="SOURCE_VERIFIED",source_sha256=lock["source_sha256"]))
        data,verified,observed=source_inventory.read_inputs(archive,lock["source_sha256"])
        scan=source_inventory.scan(data,verified,observed)
        if scan["source_version"]!="9.1":raise ValueError("exact archive release marker not observed")
        static_path=out/"static.json";save(static_path,scan)
        report["stages"].append(dict(name="static",status=scan["scan_status"],complete=False,issues=len(scan["issues"])))
        snap=reference_snapshot.snapshot(SimpleNamespace(binary=a.binary,output=str(out/"runtime"),profile=a.profile,
            expected_binary_sha256=a.binary_sha256,all_help=True,allow_mismatch_smoke=False,
            command_seconds=10,total_seconds=a.total_seconds,command_bytes=4*1024*1024,
            total_bytes=64*1024*1024,help_limit=10000))
        report["stages"].append(dict(name="runtime",status="OBSERVED" if snap["complete"] else "PARTIAL",classification=snap["reference"]["classification"]))
        runtime_path=out/"runtime"/"snapshot.json"
        draft=reconcile_catalog.reconcile(scan,snap,dict(source=lock["source_sha256"],binary=a.binary_sha256),diagnostic=True)
        draft["input_sha256"]=dict(source_report=digest_file(static_path),runtime_report=digest_file(runtime_path),overrides=None)
        draft_path=out/"draft.json";save(draft_path,draft)
        report["stages"].append(dict(name="reconciliation",status="DIAGNOSTIC_ONLY",counts=draft["counts"]))
        store=out/"objects";store.mkdir(mode=0o700)
        selected={}
        def add(role,path,expected=None):
            h=digest_file(path)
            if expected is not None and h!=expected:raise ValueError("evidence digest changed")
            selected.setdefault((role,h),str(path))
        for role,filename,field in [("reference-archive",reference_fetch.ARCHIVE,"source_sha256"),("reference-signature",reference_fetch.SIGNATURE,"signature_sha256"),("reference-key",reference_fetch.KEY,"key_sha256")]:
            add(role,src_dir/filename,lock[field])
        add("reference-lock",lock_path)
        add("static-inventory",static_path)
        add("snapshot",runtime_path)
        # Preserve the draft explicitly; never treat it as an accepted index.
        add("draft-reconciliation",draft_path,digest_file(draft_path))
        for c in snap["commands"]:
            for stream in ("stdout","stderr"):
                desc=c[stream];add("raw-log",out/"runtime"/desc["path"],desc["sha256"])
        items=[(role,h,path) for (role,h),path in sorted(selected.items())]
        # Share identical logs by digest; stage bounded batches rather than drop rows.
        for i in range(0,len(items),16):
            batch=items[i:i+16]
            result=evidence_store.stage(str(store),batch)
            report["object_manifests"].append(result["manifest_sha256"])
        report["stages"].append(dict(name="storage",status="STAGED",unique_role_objects=len(items),manifests=len(report["object_manifests"])))
        report["collection_outcome"]="STAGED"
    except (OSError,ValueError,TypeError,KeyError,AttributeError,RuntimeError,tarfile.TarError,lzma.LZMAError,subprocess.SubprocessError) as exc:
        # No private input path or raw exception included in the report.
        report["failure"]=type(exc).__name__
        report["stages"].append(dict(name="collection",status="BLOCKED"))
    finally:
        save(out/"collection.json",report)
    return report
def main(argv=None):
    p=argparse.ArgumentParser(description=__doc__)
    for key in ("inputs","binary","binary-sha256","profile","output"):p.add_argument("--"+key,required=True)
    p.add_argument("--total-seconds",type=int,default=900)
    a=p.parse_args(argv)
    if not Path(a.binary).is_absolute() or a.binary.startswith(("//",chr(92)*2)):p.error("require an absolute local binary path")
    if not re.fullmatch("[a-f0-9]{64}",a.binary_sha256):p.error("expected lowercase SHA256")
    if not re.fullmatch("[A-Za-z0-9][A-Za-z0-9._-]{0,95}",a.profile):p.error("invalid profile")
    if not 1<=a.total_seconds<=3600:p.error("total seconds outside 1..3600")
    try:r=collect(a)
    except (OSError,ValueError) as exc:
        print(json.dumps({"status":"BLOCKED","failure":type(exc).__name__}));return 2
    print(json.dumps({"status":r["status"],"collection_outcome":r["collection_outcome"],"stages":r["stages"],"inventory_locked":False,"release_authorized":False},sort_keys=True))
    return 3 if r["collection_outcome"]=="STAGED" else 2  # actual freeze/qualification always separate
if __name__=="__main__":sys.exit(main())
