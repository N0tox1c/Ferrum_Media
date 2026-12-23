#!/usr/bin/env python3
"""Read-only, fail-closed Ferrum release contract validator (stdlib only)."""
import argparse
import collections
import hashlib
import json
from pathlib import Path
import re
import sys
from reference_snapshot import HELP, NAME, help_ok, parse as parse_listing

ROOT = Path(__file__).resolve().parents[1]
GATES = [f"R{i:02}" for i in range(13)]
EDGES = [[], [0], [1], [2], [2], [2], [2, 4], [3, 5], [3, 4, 5],
         [3, 4, 5, 6, 8], [7, 9], list(range(11)), [11]]
FAMILIES = set("utility codec parser bsf format io protocol filter dsp device hw cli probe play sdk abi platform".split())
SYSTEMS = {"windows", "linux", "macos", "android", "ios"}
REQUIRE_LANG = dict(CORE=7, IO=3, GRAPH=5, RT=5, CODEC=8, DSP=5, FMT=6,
                    FILTER=5, NET=5, HW=5, DEV=3, PLAY=4, CLI=6, SDK=5,
                    ABI=3, PLAT=6, LEGAL=3, COMPAT=4, QA=8, SAFE=5, PERF=5)
REQUIREMENTS = {f"{k}-{i:02}" for k, n in REQUIRE_LANG.items() for i in range(1, n+1)}
STATUSES = set("OPEN IN_PROGRESS PARTIAL BLOCKED DONE VERIFIED N/A".split())
RESULTS = set("PASS FAIL NOT_RUN UNKNOWN N/A".split())
POLICIES = set("inventory_locked all_applicable_required_rows_verified all_gates_r00_r11_verified_on_candidate required_checks_pass legal_distribution_review independent_review owner_approval".split())
ROW_KEYS = set("id reference reference_revision reference_build_profile family name operation variant target provider required comparator case_ids gate".split())
EVID_KEYS = set("candidate_sha report_sha check_result platform reviewer required_checks_pass".split())


class Invalid(ValueError):
    """Malformed inputs (unlike open release blockers)."""


def demand(condition, message):
    if not condition:
        raise Invalid(message)


def string(x):
    return isinstance(x, str) and bool(x.strip())


def digest(x, n):
    return isinstance(x, str) and re.fullmatch(f"[0-9a-f]{{{n}}}", x) is not None


def strings(x, label, empty=False):
    demand(isinstance(x, list) and (empty or x) and all(map(string, x)) and
           len(x) == len(set(x)), f"{label}: expected unique string array")
    return set(x)


def objects(x, label):
    demand(isinstance(x, list) and x, f"{label}: expected nonempty object array")
    out = {}
    for item in x:
        demand(isinstance(item, dict) and string(item.get("id")), f"{label}: missing id")
        key = item["id"]
        demand(key not in out, f"{label}: duplicate {key}")
        out[key] = item
    return out


def parse(data):
    def pairs(xs):
        obj = {}
        for k, v in xs:
            demand(k not in obj, f"duplicate JSON key {k}")
            obj[k] = v
        return obj
    obj = json.loads(data, object_pairs_hook=pairs, parse_constant=lambda x: demand(False, x))
    demand(isinstance(obj, dict), "expected JSON object")
    return obj


def sha(data):
    return hashlib.sha256(data).hexdigest()


class Review:
    def __init__(self, a):
        self.a = a
        self.blocks = []
        self.counts = {}
        self.root = a.root

    def block(self, ok, reason):
        if not ok:
            self.blocks.append(reason)

    def json_blob(self, key):
        demand(digest(key, 64), "expected SHA-256 object name")
        try:
            raw = (self.a.evidence_dir / key).read_bytes()
        except FileNotFoundError:
            raise Invalid(f"missing content-addressed object: {key}") from None
        demand(sha(raw) == key, f"object digest mismatch: {key}")
        return parse(raw)

    def verify_blob(self, key):
        demand(digest(key, 64), "expected content-addressed SHA-256 object name")
        h = hashlib.sha256()
        size = 0
        with (self.a.evidence_dir / key).open("rb") as f:
            for part in iter(lambda: f.read(1024 * 1024), b""):
                size += len(part)
                h.update(part)
        demand(size > 0 and h.hexdigest() == key, f"capture/archive digest mismatch: {key}")

    def evidence(self, subject, state, e, platform, cases, profile=None, provider=None):
        if e is None:
            demand(state != "VERIFIED", f"{subject}: VERIFIED without report")
            return
        demand(isinstance(e, dict) and set(e) == EVID_KEYS, f"{subject}: malformed evidence")
        demand(digest(e["candidate_sha"], 40) and digest(e["report_sha"], 64) and
               string(e["reviewer"]) and string(e["platform"]) and
               e["check_result"] in RESULTS and type(e["required_checks_pass"]) is bool,
               f"{subject}: invalid evidence fields")
        demand(platform is None or e["platform"] == platform, f"{subject}: evidence target mismatch")
        demand(e["required_checks_pass"] == (e["check_result"] == "PASS"), f"{subject}: inconsistent check summary")
        if state == "VERIFIED":
            demand(e["check_result"] == "PASS" and e["required_checks_pass"], f"{subject}: VERIFIED with failed/absent checks")
        if self.a.candidate:
            self.block(e["candidate_sha"] == self.a.candidate, f"{subject}: stale evidence for another candidate")
        if not self.a.evidence_dir:
            self.block(False, f"{subject}: evidence directory not supplied")
            return
        r = self.json_blob(e["report_sha"])
        demand(r.get("kind") == "qualification-v1" and r.get("subject") == subject and
               all(r.get(k) == e[k] for k in ("candidate_sha", "platform", "reviewer", "check_result")) and
               (profile is None or (r.get("reference_build_profile") == profile and r.get("provider") == provider)),
               f"{subject}: report not bound to subject/candidate/target/reviewer/provider")
        if self.a.inventory_sha256:
            demand(r.get("inventory_sha256") == self.a.inventory_sha256, f"{subject}: report from a different inventory")
        checks = r.get("checks")
        demand(isinstance(checks, dict) and checks and all(string(k) and v in RESULTS for k, v in checks.items()),
               f"{subject}: invalid check map")
        if state == "VERIFIED":
            demand(cases <= checks.keys() and set(checks.values()) == {"PASS"}, f"{subject}: failing/missing named check")

    def graph(self):
        g = parse((self.root / "compat/release-gates.json").read_bytes())
        reqtext = (self.root / "docs/architecture/REQUIREMENTS.md").read_text()
        refs = re.findall(r"^\| ([A-Z]+-\d+) \| (R\d\d) \|", reqtext, re.M)
        reqs = dict(refs)
        demand(len(reqs) == len(refs) and set(reqs) == REQUIREMENTS, "requirement catalog missing/duplicate/unrecognized IDs")
        demand(set(reqs.values()) <= set(GATES), "unknown requirement gate")
        demand(type(g.get("schema_version")) is int and g["schema_version"] == 1 and
               g.get("runtime_ffmpeg_dependency_allowed") is False, "wrong release schema/policy")
        demand(strings(g["statuses"], "statuses") == STATUSES and strings(g["check_results"], "check_results") == RESULTS,
               "status/check enums changed")
        demand(set(g["release_requires"]) == POLICIES and all(v is True for v in g["release_requires"].values()),
               "release prerequisites removed or weakened")
        gates = objects(g["gates"], "gates")
        demand(gates.keys() == set(GATES), "gate IDs must be exactly R00..R12")
        for i, key in enumerate(GATES):
            item = gates[key]
            deps = strings(item["depends_on"], key + ".deps", True)
            demand(deps == {GATES[j] for j in EDGES[i]}, key + ": dependencies changed (missing, unknown or cyclic)")
            need = strings(item["requirement_ids"], key + ".requirements", True)
            demand(need == {r for r, k in reqs.items() if k == key}, key + ": requirement mapping mismatch")
            status = item["status"]
            demand(status in STATUSES - {"N/A"} and string(item["title"]) and string(item["acceptance"]), key + ": invalid gate")
            if status == "DONE":
                demand(all(gates[d]["status"] in {"DONE", "VERIFIED"} for d in deps), key + ": prerequisite implementation not complete")
            if status == "VERIFIED":
                demand(all(gates[d]["status"] == "VERIFIED" for d in deps), key + ": prerequisite not VERIFIED")
            self.block(status == "VERIFIED", f"{key}: {status}")
            if key == "R12":
                need |= {"legal_distribution_review", "independent_review", "owner_approval"}
            self.evidence("gate:"+key, status, item["evidence"], None, need)
        ref = g["reference"]
        demand(ref.get("release") == "FFmpeg 9.1", "reference is not FFmpeg 9.1")
        self.block(g.get("document_status") == "QUALIFICATION", "release-gates.json is not QUALIFICATION")
        self.block(ref.get("inventory_locked") is True and digest(ref.get("source_sha256"), 64) and
                   digest(ref.get("revision"), 40), "reference source/revision/inventory not locked")
        self.counts["verified_gates"] = sum(x["status"] == "VERIFIED" for x in gates.values())
        return ref

    def inventory(self, ref):
        a = self.a
        raw = a.inventory.read_bytes()
        lock = parse(raw)
        demand(lock.get("kind") == "frozen-denominator-v1", "expected independent frozen denominator, not sample or capture")
        self.block(a.inventory_sha256 == sha(raw), "frozen denominator SHA-256 does not match independently supplied digest")
        demand(lock.get("reference_revision") == ref["revision"] and lock.get("source_sha256") == ref["source_sha256"]
               and digest(lock.get("reference_revision"), 40) and digest(lock.get("source_sha256"), 64),
               "reference metadata mismatch or not pinned")
        self.verify_blob(lock["source_sha256"])
        provenance_hash = lock.get("reference_lock_sha256")
        provenance = self.json_blob(provenance_hash)
        demand(sha((self.root / "compat/reference.lock.json").read_bytes()) == provenance_hash
               and provenance.get("status") == "SOURCE_VERIFIED"
               and provenance.get("release") == "9.1"
               and provenance.get("source_sha256") == ref["source_sha256"]
               and provenance.get("git_revision") == ref["revision"]
               and provenance.get("primary_fingerprint") == "FCF986EA15E6E293A5644F10B4322F04D67658D8"
               and digest(str(provenance.get("signing_fingerprint", "")).lower(), 40),
               "reference release provenance missing, unverified or inconsistent")
        for key in ("signature_sha256", "key_sha256"):
            self.verify_blob(provenance.get(key))
        profiles = objects(lock.get("profiles"), "profiles")
        demand({p["system"] for p in profiles.values()} >= SYSTEMS and all(string(p.get("target")) for p in profiles.values()),
               "profiles lack desktop/mobile coverage or target")
        caps = objects(lock.get("rows"), "denominator.rows")
        demand({r.get("family") for r in caps.values()} == FAMILIES, "denominator lacks full capability families")
        demand({r.get("reference_build_profile") for r in caps.values()} == set(profiles), "profile omitted from denominator")
        required = set()
        identities = set()
        for key, r in caps.items():
            demand(ROW_KEYS <= r.keys() <= ROW_KEYS | {"exclusion_reason"} and
                   all(string(r[k]) for k in ROW_KEYS - {"required", "case_ids"}) and
                   r["reference"] == "FFmpeg-9.1" and r["reference_revision"] == ref["revision"] and
                   r["gate"] in GATES and r["target"] == profiles[r["reference_build_profile"]]["target"] and
                   type(r["required"]) is bool and r["provider"] in {"native-rust","external","os","unimplemented"},
                   key + ": invalid frozen row")
            identity = tuple(r[k] for k in ("reference_build_profile","family","name","operation","variant","target","provider"))
            demand(identity not in identities, key + ": duplicate capability identity")
            identities.add(identity)
            strings(r["case_ids"], key+".case_ids", not r["required"])
            if r["required"]:
                required.add(key)
            else:
                demand(string(r.get("exclusion_reason")), key + ": optional without frozen exclusion reason")
        demand(required, "empty mandatory denominator")
        # Raw inventories are NOT the denominator. The reviewed reconciliation indexes
        # link independent source/static/runtime observations to the frozen rows.
        for pk, p in profiles.items():
            present = set()
            build = self.json_blob(p["build_provenance_sha256"])
            demand(build.get("kind") == "reference-build-provenance-v1"
                   and build.get("release") == "9.1"
                   and build.get("profile") == pk and build.get("target") == p["target"]
                   and build.get("reference_revision") == ref["revision"]
                   and build.get("source_sha256") == ref["source_sha256"]
                   and digest(build.get("binary_sha256"), 64)
                   and build.get("binary_sha256") == p.get("binary_sha256")
                   and string(p.get("capture_host_os")) and string(p.get("capture_host_machine"))
                   and build.get("capture_host_os") == p["capture_host_os"]
                   and build.get("capture_host_machine") == p["capture_host_machine"]
                   and build.get("execution_kind") in {"native", "emulated", "hosted"},
                   pk + ": missing or mismatched reference build provenance")
            for kind in ("source", "static", "runtime"):
                rec = self.json_blob(p[kind+"_index"])
                demand(rec.get("kind") == kind+"-reconciliation-v1" and rec.get("profile") == pk and
                       rec.get("reference_revision") == ref["revision"] and rec.get("target") == p["target"]
                       and rec.get("source_sha256") == ref["source_sha256"] and rec.get("release") == "9.1",
                       pk + ": wrong provenance of " + kind + " index")
                self.verify_blob(rec.get("capture_sha256"))
                if kind == "runtime":
                    snapshot = self.json_blob(rec["capture_sha256"])
                    sr = snapshot.get("reference", {})
                    catalog_keys = {"encoders","decoders","muxers","demuxers","formats","codecs","filters","bsfs","protocols","devices","hwaccels"}
                    demand(snapshot.get("schema_version") == 1
                           and snapshot.get("complete") is True
                           and snapshot.get("issues") == []
                           and set(snapshot.get("catalogs", {})) == catalog_keys
                           and sr.get("expected_version") == "9.1"
                           and sr.get("version_token") == "9.1"
                           and sr.get("classification") == "EXACT_LABEL_ONLY"
                           and sr.get("exact_version_label") is True and sr.get("digest_match") is True
                           and sr.get("binary_unchanged") is True
                           and sr.get("binary_sha256") == p["binary_sha256"]
                           and sr.get("expected_binary_sha256") == p["binary_sha256"],
                           pk + ": runtime capture is not exact complete reference snapshot")
                    demand(snapshot.get("profile", {}).get("label") == pk
                           and snapshot["profile"].get("os") == p["capture_host_os"]
                           and snapshot["profile"].get("machine") == p["capture_host_machine"],
                           pk + ": runtime snapshot profile/host mismatch")
                    demand(all(not catalog.get("parse_gaps") and catalog.get("rows")
                               for catalog in snapshot["catalogs"].values()), pk + ": incomplete catalog")
                    h = snapshot.get("help", {})
                    demand(h.get("requested_all") is True and h.get("untested") == 0
                           and h.get("selectors_discovered") == h.get("recognized") == h.get("attempted")
                           and type(h.get("recognized")) is int and h["recognized"] > 0,
                           pk + ": incomplete component help")
                    commands = snapshot.get("commands")
                    demand(isinstance(commands, list) and commands, pk + ": snapshot commands missing")
                    expected_help = {}
                    for cat, spec in snapshot["catalogs"].items():
                        for row in spec["rows"]:
                            name = row.get("name")
                            aliases = row.get("aliases", [])
                            demand(isinstance(name, str) and NAME.fullmatch(name)
                                   and isinstance(aliases, list)
                                   and all(isinstance(a, str) and NAME.fullmatch(a) for a in aliases),
                                   pk + ": invalid listed component identity")
                            if cat in HELP:
                                expected_help.setdefault(HELP[cat] + "=" + name, set()).update(aliases)
                            if cat == "devices":
                                for direction in row.get("direction", []):
                                    demand(direction in {"mux", "demux"}, pk + ": invalid device direction")
                                    expected_help.setdefault(direction + "er=" + name, set()).update(aliases)
                    demand(h["recognized"] == len(expected_help), pk + ": component help count mismatch")
                    command_keys = set()
                    for c in commands:
                        demand(string(c.get("key")) and c["key"] not in command_keys
                               and c.get("status") == "ok" and c.get("returncode") == 0,
                               pk + ": failed or duplicate snapshot command")
                        command_keys.add(c["key"])
                        logs = []
                        for stream in ("stdout", "stderr"):
                            # Empty logs are valid; verify hash and length, not content claims.
                            desc = c[stream]
                            digest_key = desc.get("sha256")
                            demand(digest(digest_key, 64), pk + ": snapshot log hash absent")
                            raw_log = (self.a.evidence_dir / digest_key).read_bytes()
                            demand(sha(raw_log) == digest_key and len(raw_log) == desc.get("bytes"),
                                   pk + ": snapshot raw log mismatch")
                            logs.append(raw_log)
                        data = logs[0] + (b"\n" if logs[0] and logs[1] else b"") + logs[1]
                        key = c["key"]
                        if key == "version":
                            demand(re.match(rb"ffmpeg version 9\.1(?:\s|$)", data) is not None, pk + ": raw version mismatch")
                        if key in catalog_keys:
                            rows, gaps = parse_listing(key, data)
                            demand(not gaps and rows == snapshot["catalogs"][key]["rows"], pk + ": raw catalog mismatch")
                        if "=" in key:
                            demand(key in expected_help, pk + ": unexpected help selector")
                            kind, name = key.split("=", 1)
                            demand(c.get("argv") == ["-hide_banner", "-nostdin", "-h", key]
                                   and help_ok(kind, data, name, expected_help[key]),
                                   pk + ": wrong or missing help response")
                    demand(set(expected_help) <= command_keys, pk + ": component help command missing")
                    demand(catalog_keys | {"version","buildconf","full-help","pix-fmts","sample-fmts","layouts","dispositions"} <= command_keys,
                           pk + ": snapshot command coverage incomplete")
                links = objects(rec.get("entries"), pk+"."+kind)
                for ent in links.values():
                    ids = strings(ent["row_ids"], "mapped observation")
                    demand(ids <= caps.keys() and all(caps[x]["reference_build_profile"] == pk for x in ids),
                           "observation maps outside profile")
                    present |= ids
            demand(present == {k for k, v in caps.items() if v["reference_build_profile"] == pk},
                   pk + ": unmapped denominator row")
        return caps, required, sha(raw)

    def matrix(self, ref, caps, required, locked_hash):
        m = parse(self.a.matrix.read_bytes())
        demand(m.get("kind") == "candidate-matrix-v1" and m.get("inventory_sha256") == locked_hash and
               m.get("candidate_sha") == self.a.candidate, "candidate matrix not bound to lock and candidate")
        rows = objects(m.get("rows"), "matrix")
        demand(rows.keys() == caps.keys(), "matrix differs from frozen denominator (missing/extra row)")
        # Candidate manifest is produced via installed candidate discovery, not the matrix.
        runtime = self.json_blob(m["candidate_manifest_sha256"])
        demand(runtime.get("kind") == "installed-capabilities-v1" and runtime.get("candidate_sha") == self.a.candidate
               and runtime.get("inventory_sha256") == locked_hash, "wrong installed candidate manifest")
        enabled = strings(runtime["enabled_row_ids"], "installed.enabled_rows", True)
        demand(enabled <= caps.keys(), "unknown installed capability ID")
        hidden = required - enabled
        self.block(not hidden, f"installed build suppresses {len(hidden)} required feature(s): {', '.join(sorted(hidden)[:8])}")
        progress = collections.defaultdict(collections.Counter)
        for key, row in rows.items():
            frozen = caps[key]
            demand(ROW_KEYS | {"status","evidence"} <= row.keys() <= ROW_KEYS | {"status","evidence","exclusion_reason"} and
                   all(type(row.get(k)) is type(v) and row[k] == v for k,v in frozen.items()), key + ": frozen capability mutated")
            status = row["status"]
            demand(status in STATUSES and (status not in {"N/A","BLOCKED"} or string(row.get("exclusion_reason"))), key + ": invalid status/reason")
            if status == "VERIFIED":
                demand(row["provider"] != "unimplemented" and row["case_ids"] and key in enabled, key + ": verified but not implemented/visible/testable")
            self.evidence("row:"+key, status, row["evidence"], row["target"], set(row["case_ids"]), row["reference_build_profile"],row["provider"])
            if key in required:
                self.block(status == "VERIFIED", key + ": mandatory row " + status)
                progress[row["reference_build_profile"]][status] += 1
        self.counts.update(required_rows=len(required), total_rows=len(rows), by_profile=progress)

    def run(self):
        ref = self.graph()
        a = self.a
        for arg in ("candidate","inventory","inventory_sha256","matrix","evidence_dir"):
            self.block(getattr(a,arg) is not None, "missing " + arg)
        if a.inventory and a.evidence_dir:
            caps, required, locked_hash = self.inventory(ref)
            if a.matrix and a.candidate:
                self.matrix(ref, caps, required, locked_hash)
        return not self.blocks


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--root", type=Path, default=ROOT)
    parser.add_argument("--mode", choices=("inspect","full"), default="inspect")
    parser.add_argument("--candidate", help="exact candidate Git SHA1 (40 lowercase hex)")
    parser.add_argument("--inventory", type=Path)
    parser.add_argument("--inventory-sha256", help="independently approved frozen denominator digest")
    parser.add_argument("--matrix", type=Path)
    parser.add_argument("--evidence-dir",type=Path)
    a = parser.parse_args()
    check = Review(a)
    try:
        demand(a.candidate is None or digest(a.candidate,40), "invalid candidate SHA")
        demand(a.inventory_sha256 is None or digest(a.inventory_sha256,64), "invalid expected denominator digest")
        ready = check.run()
        code = 0 if ready or a.mode == "inspect" else 1
        result = "EVIDENCE_CONSISTENT" if ready else "BLOCKED"
    except (OSError,ValueError,TypeError,KeyError,AttributeError) as err:
        code, result = 2, "INVALID"
        check.blocks.append(str(err))
    print(json.dumps(dict(mode=a.mode, result=result, full_ready=False, evidence_consistent=result=="EVIDENCE_CONSISTENT",
                          counts=check.counts, blockers=check.blocks, release_authorized=False), ensure_ascii=False))
    return code


if __name__ == "__main__":
    sys.exit(main())
