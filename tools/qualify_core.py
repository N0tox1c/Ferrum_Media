#!/usr/bin/env python3
"""Offline core build evidence collector; structural report, not release acceptance.
Use explicit installed toolchain executables (not rustup shims).
"""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parents[1]
VERSION = "1.85.1"

def sha(p):
    h = hashlib.sha256()
    with p.open("rb") as f:
        for chunk in iter(lambda: f.read(1024*1024), b""):
            h.update(chunk)
    return h.hexdigest()

def source_manifest(root):
    paths = [root / n for n in ("Cargo.toml", "Cargo.lock", "rust-toolchain.toml")]
    for crate in ("fm-core", "fm-foundation"):
        base = root / "crates" / crate
        paths.append(base / "Cargo.toml")
        paths.extend(base.rglob("*.rs"))
    result = {}
    for p in sorted(paths):
        if not p.is_file() or p.is_symlink():
            raise ValueError(f"not a regular source file: {p}")
        result[p.relative_to(root).as_posix()] = sha(p)
    return result

def run(name, args, out, env, timeout):
    log = out / (name + ".log")
    start = time.monotonic()
    status, rc = "ERROR", None
    with log.open("xb") as f:
        try:
            p = subprocess.run(args, cwd=out, env=env, stdin=subprocess.DEVNULL,
                               stdout=f, stderr=subprocess.STDOUT, timeout=timeout)
            rc = p.returncode
            status = "PASS" if rc == 0 else "FAIL"
        except subprocess.TimeoutExpired:
            status = "TIMEOUT"
            f.write(b"\ncollector timeout\n")
        except OSError as e:
            f.write(f"\ncollector could not start process: {e}\n".encode())
    return {"name": name, "argv": args, "status": status, "exit_code": rc,
            "elapsed_seconds": round(time.monotonic()-start,3),
            "log": log.name, "sha256": None if status=="TIMEOUT" else sha(log),
            "log_sealed": status!="TIMEOUT"}

def exact_version(record, out, component):
    if record["status"] != "PASS":
        return False
    output = (out / record["log"]).read_text(errors="replace").strip()
    return bool(re.match(r"^"+re.escape(component)+r" "+re.escape(VERSION)+r"(?:\s|$)", output))

def harness_counts(log):
    """Require actual standard Rust harness summaries, including zero-test suites."""
    pattern = re.compile(r"^test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out;",re.M)
    rows = [tuple(map(int,m.groups())) for m in pattern.finditer(log)]
    return {"suites":len(rows),"passed":sum(r[0] for r in rows),
            "all_unfiltered":bool(rows) and all(not any(r[1:]) for r in rows)}

def expected_tests(root, manifest):
    return sum(len(re.findall(r"#\[test\]",(root / p).read_text(encoding="utf-8")))
               for p in manifest if p.endswith(".rs"))


# Contract for this workspace, not a generic Rust parser. A new target or a
# nontrivial test declaration must be reviewed before it can count as evidence.
LIBS = {"fm_core": "fm-core", "fm_foundation": "fm-foundation"}
TARGETS = {
    "fm_core": "crates/fm-core/src/lib.rs",
    "fm_foundation": "crates/fm-foundation/src/lib.rs",
    "fm_check_reference": "crates/fm-foundation/src/main.rs",
    "fm_make_fixture": "crates/fm-foundation/src/bin/fm-make-fixture.rs",
    "core_contract": "crates/fm-core/tests/core_contract.rs",
    "r01_vertical": "crates/fm-core/tests/r01_vertical.rs",
    "check_reference": "crates/fm-foundation/tests/check_reference.rs",
    "make_fixture": "crates/fm-foundation/tests/make_fixture.rs",
}
TEST = re.compile(r'#\[test\]\s*(?:#\[cfg\(target_os\s*=\s*"([^"]+)"\)\]\s*)?fn\s+(\w+)\s*\(')
SUMMARY = re.compile(r"test result: ok\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out;.*")

def qualified_cases(contents, path, entry):
    """Scan our flat modules / explicitly delimited top-level test modules.
    Unknown indentation/module arrangements fail closed, not a Rust AST parser.
    """
    prefix = []
    if path != entry:
        relative = Path(path).relative_to(Path(entry).parent)
        if len(relative.parts) != 1 or relative.name == "mod.rs":
            raise ValueError("unreviewed Rust module path: "+path)
        prefix.append(relative.stem)
    # Current workspace uses unindented mod declarations and an unindented
    # closing brace. Require a clear, top-level scope for every test.
    events = re.compile(r"^(?:(?:pub(?:\([^)]*\))? )?mod (\w+)\s*\{|\}[ \t]*(?://[^\n]*)?$)",re.M)
    line_modules=list(events.finditer(contents))
    matches=list(TEST.finditer(contents))
    if len(matches)!=contents.count("#[test]"):
        raise ValueError("unsupported Rust test declaration: "+path)
    i=0
    scope=None
    for m in matches:
        while i<len(line_modules) and line_modules[i].start()<m.start():
            scope=line_modules[i].group(1)
            i+=1
        line_start=contents.rfind("\n",0,m.start())+1
        indent=contents[line_start:m.start()]
        if indent!=("    " if scope else ""):
            raise ValueError("unsupported Rust test scope: "+path)
        cfg,name=m.groups()
        yield cfg,"::".join(prefix+([scope] if scope else [])+[name])


def suite_contract(root, manifest, os_name):
    if not os_name:
        raise ValueError("rustc target_os not identified")
    plan = {t:{"entry":path,"cases":[],"excluded_by_target":[],"sources":{}}
            for t,path in TARGETS.items()}
    for key in LIBS:
        plan["doc:"+key] = {"entry":TARGETS[key],"cases":[],"excluded_by_target":[],"sources":{}}
    if not set(TARGETS.values()) <= manifest.keys():
        raise ValueError("required Cargo test target source absent")
    direct = {v:k for k,v in TARGETS.items()}
    for path in sorted(manifest):
        if not path.endswith(".rs"):
            continue
        key = direct.get(path)
        if key is None:
            prefix = path.split("/")
            if len(prefix)<4 or prefix[2]!="src" or prefix[3]=="bin" or prefix[1] not in LIBS.values():
                raise ValueError("unassigned test target: "+path)
            key=prefix[1].replace("-","_")
        item=plan[key]
        item["sources"][path]=manifest[path]
        if key in LIBS:
            plan["doc:"+key]["sources"][path]=manifest[path]
        contents=(root/path).read_text(encoding="utf-8")
        cases=qualified_cases(contents,path,item["entry"])
        for cfg,name in cases:
            if not cfg or cfg==os_name:
                item["cases"].append(name)
            else:
                item["excluded_by_target"].append({"name":name,"target_os":cfg})
    return plan

def verify_suites(log, plan):
    observed, issues, current = {}, [], None
    for line in log.splitlines():
        stripped=line.strip()
        header=re.fullmatch(r"Running (?:unittests )?(.+?) \((.+)\)",stripped)
        doc=re.fullmatch(r"Doc-tests ([\w-]+)",stripped)
        if header or doc:
            if header:
                source, exe = (x.replace("\\","/") for x in header.groups())
                match=re.fullmatch(r"([\w-]+)-[a-fA-F0-9]+(?:\.exe)?",exe.rsplit("/",1)[-1])
                target=match.group(1).replace("-","_") if match else ""
                entry=TARGETS.get(target,"")
                if not entry or source not in {entry,entry.split("/",2)[-1]}:
                    issues.append("unknown target/source: "+stripped)
            else:
                target="doc:"+doc.group(1).replace("-","_")
            if target not in plan or target in observed:
                issues.append("unexpected/duplicate harness: "+target)
            current={"cases":[],"summary":[],"runs":[]}
            observed[target]=current
            continue
        summary=SUMMARY.fullmatch(stripped)
        case=re.fullmatch(r"test ([\w:]+) \.\.\. ok",stripped)
        start=re.fullmatch(r"running (\d+) tests?",stripped)
        if summary or case or start:
            if current is None:
                issues.append("unattributed harness output")
            elif summary:
                current["summary"].append(tuple(map(int,summary.groups())))
            elif case:
                current["cases"].append(case.group(1))
            else:
                current["runs"].append(int(start.group(1)))
    for key,item in plan.items():
        obs=observed.get(key)
        expected=item["cases"]
        if obs is None:
            issues.append("missing harness: "+key)
        elif (len(set(obs["cases"]))!=len(obs["cases"]) or
              sorted(obs["cases"])!=sorted(expected) or
              obs["runs"]!=[len(expected)] or obs["summary"]!=[(len(expected),0,0,0,0)]):
            issues.append("case identity/count/status mismatch: "+key)
    return {"ok": not issues, "issues":issues, "observed":observed}

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cargo", type=Path)
    parser.add_argument("--rustc", type=Path)
    parser.add_argument("--rustdoc", type=Path)
    parser.add_argument("--out", type=Path)
    parser.add_argument("--timeout", type=int, default=900)
    parser.add_argument("--source-plan", metavar="TARGET_OS",
        help="print a source-only handoff for an assumed Rust target_os; never compiles or qualifies")
    args = parser.parse_args()
    collector_before=sha(Path(__file__))
    if args.source_plan is not None:
        if any((args.cargo,args.rustc,args.rustdoc,args.out)) or not re.fullmatch(r"[a-z0-9_]+",args.source_plan):
            parser.error("--source-plan takes one target_os and no qualification arguments")
        manifest=source_manifest(ROOT)
        plan=suite_contract(ROOT,manifest,args.source_plan)
        print(json.dumps({"schema":2,"scope":"CORE_SOURCE_PLAN_ONLY","result":"NOT_RUN",
                          "release_authorized":False,"collector_sha256":collector_before,
                          "assumed_target_os":args.source_plan,"source_manifest":manifest,
                          "suite_contract":plan},indent=2,sort_keys=True))
        return 0
    if not all((args.cargo,args.rustc,args.rustdoc,args.out)):
        parser.error("qualification requires --cargo, --rustc, --rustdoc and --out")
    if not 1 <= args.timeout <= 3600:
        parser.error("timeout must be 1..3600 seconds")
    executables = []
    for p in (args.cargo,args.rustc,args.rustdoc):
        if not p.is_absolute() or not p.is_file():
            parser.error("supply absolute paths to installed cargo, rustc and rustdoc")
        executables.append(str(p.resolve()))
    cargo,rustc,rustdoc = executables
    out = args.out.resolve()
    if out == ROOT or ROOT in out.parents:
        parser.error("use a new output directory outside source tree")
    before = source_manifest(ROOT)
    tools = (("cargo",cargo),("rustc",rustc),("rustdoc",rustdoc))
    tool_hashes = {name:sha(Path(path)) for name,path in tools}
    expected = expected_tests(ROOT,before)
    for parent in (out,*out.parents):
        if any((parent/".cargo"/n).exists() for n in ("config","config.toml")):
            parser.error("output ancestors contain Cargo config; select a clean location")
    out.mkdir(parents=False,exist_ok=False)
    # Explicit trusted system/linker environment only; no inherited runner,
    # wrapper, target, toolchain override or Cargo home configuration.
    allowed={"PATH","SYSTEMROOT","WINDIR","TEMP","TMP","TMPDIR","HOME","USERPROFILE",
             "COMSPEC","PATHEXT","LIB","LIBPATH","INCLUDE","VCTOOLSINSTALLDIR","WINDOWSSDKDIR",
             "LANG","LC_ALL"}
    env={k:v for k,v in os.environ.items() if k.upper() in allowed}
    home=out/"cargo-home";home.mkdir()
    env.update({"RUSTC":rustc,"RUSTDOC":rustdoc,"CARGO_NET_OFFLINE":"true",
                "CARGO_HOME":str(home),"CARGO_TARGET_DIR":str(out/"target"),
                "CARGO_TERM_COLOR":"never"})
    steps = [run("cargo-version",[cargo,"--version"],out,env,30),
             run("rustc-version",[rustc,"--version"],out,env,30),
             run("rustdoc-version",[rustdoc,"--version"],out,env,30),
             run("rustc-host",[rustc,"-vV"],out,env,30)]
    pinned = all(exact_version(steps[i],out,n) for i,n in enumerate(("cargo","rustc","rustdoc")))
    host_match = re.search(r"^host: ([A-Za-z0-9_-]+)$",(out/"rustc-host.log").read_text(errors="replace"),re.M) if steps[3]["status"]=="PASS" else None
    host = host_match.group(1) if host_match and steps[3]["status"]=="PASS" else None
    counts=None
    plan=None
    suite_check=None
    target_os=None
    if pinned and host:
        cfg=run("target-cfg",[rustc,"--print","cfg","--target",host],out,env,30)
        steps.append(cfg)
        if cfg["status"]=="PASS":
            names=re.findall(r'^target_os="([a-z0-9_]+)"$',(out/cfg["log"]).read_text(errors="replace"),re.M)
            if len(names)==1:
                target_os=names[0]
                try:
                    plan=suite_contract(ROOT,before,target_os)
                except ValueError as exc:
                    suite_check={"ok":False,"issues":[str(exc)]}
    if plan is not None:
        steps.append(run("workspace-test",[cargo,"test","--manifest-path",str(ROOT/"Cargo.toml"),
                     "--target",host,"--workspace","--locked","--offline","--","--format=pretty"],out,env,args.timeout))
        if steps[-1]["status"]!="TIMEOUT":
            log=(out/"workspace-test.log").read_text(errors="replace")
            counts=harness_counts(log)
            suite_check=verify_suites(log,plan)
    else:
        steps.append({"name":"workspace-test","status":"NOT_RUN","reason":"pinned toolchain/host/suite plan not confirmed"})
    unchanged = before == source_manifest(ROOT)
    tools_unchanged = all(tool_hashes[name]==sha(Path(path)) for name,path in tools)
    collector_unchanged=collector_before == sha(Path(__file__))
    report = {"schema":2,"collector_sha256":collector_before,"collector_unchanged":collector_unchanged, "target_os":target_os,"suite_contract":plan,"suite_check":suite_check,"toolchain_expected":VERSION,"toolchain_confirmed":pinned,
              "source_manifest":before,"source_unchanged":unchanged,
              "tool_sha256":tool_hashes,"tools_unchanged":tools_unchanged,
              "steps":steps,"host":host,"expected_authored_tests":expected,"harness_counts":counts,"scope":"CORE_TEST_ONLY","release_authorized":False}
    report["result"] = "TEST_COMMAND_PASS" if pinned and unchanged and tools_unchanged and collector_unchanged and steps[-1]["status"]=="PASS" and counts and counts["all_unfiltered"] and suite_check and suite_check["ok"] else "BLOCKED"
    (out/"report.json").write_text(json.dumps(report,indent=2,ensure_ascii=False)+"\n",encoding="utf-8")
    print(report["result"])
    return 0 if report["result"]=="TEST_COMMAND_PASS" else 1

if __name__=="__main__":
    sys.exit(main())
