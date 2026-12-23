"""Synthetic observation pairs; no upstream registration or execution asserted."""
import contextlib
import hashlib
import io
import json
from pathlib import Path
import sys
import tempfile
import unittest

ROOT=Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT/"tools"))
import reconcile_catalog as m

S="1"*64
B="2"*64

def fixture():
    items=[]
    for op in sorted(m.OPS):
        family,operation=op.split(".")
        name={"filter.register":"vf_scale","format.demux":"mov","hw.codec_acceleration":"h264_cuda"}.get(op,"x")
        items.append(dict(family=family,operation=operation,name=name,symbol="ff_"+operation,source="list.c:5"))
    s=dict(schema_version=1,kind="static-registration-observations",complete=False,source_version="9.1",
           source_sha256=S,observed_archive_sha256=S,scan_status="scanned",items=items,issues=[],
           coverage={o:{"status":"scanned","observed":1} for o in m.OPS})
    cats={}
    for cat,d in {"encoders":["encode"],"decoders":["decode"],"formats":["demux"],"codecs":["decode"],
                  "bsfs":[],"filters":[],"hwaccels":[],"devices":["mux","demux"],"protocols":["input","output"],
                  "muxers":["mux"],"demuxers":["demux"]}.items():
        name={"filters":"scale","demuxers":"quicktime","formats":"quicktime"}.get(cat,"x")
        cats[cat]={"rows":[dict(name=name,aliases=["mov"] if cat=="demuxers" else [],flags="",line=5,
                                direction=d,description="synthetic")],"parse_gaps":[]}
    r=dict(schema_version=1,complete=True,issues=[],profile={"label":"linux"},
           reference=dict(classification="EXACT_LABEL_ONLY",version_token="9.1",expected_version="9.1",exact_version_label=True,digest_match=True,
                          binary_unchanged=True,binary_sha256=B,expected_binary_sha256=B),
           catalogs=cats)
    return s,r

class ReconcileTests(unittest.TestCase):
    def examine(self,s,r,**kw):
        return m.reconcile(s,r,{"source":S,"binary":B},**kw)
    def test_exact_direction_alias_and_overrides(self):
        s,r=fixture()
        d=self.examine(s,r); obs=d["runtime_observations"]
        self.assertFalse(d["inventory_locked"]); self.assertFalse(d["complete"])
        self.assertNotEqual(obs["r:linux:encoders:encode:x"]["source_id"],obs["r:linux:decoders:decode:x"]["source_id"])
        self.assertEqual(obs["r:linux:protocols:input:x"]["source_id"],obs["r:linux:protocols:output:x"]["source_id"])
        self.assertEqual(obs["r:linux:formats:demux:quicktime"]["state"],"summary-only")
        self.assertEqual(obs["r:linux:demuxers:demux:quicktime"]["state"],"alias-needs-override")
        rid="r:linux:filters:listed:scale"; self.assertEqual(obs[rid]["state"],"unmatched")
        mapped=self.examine(s,r,overrides={rid:{"source_id":"s:filter.register:ff_register","reason":"fixture name mapping"}})
        self.assertEqual(mapped["runtime_observations"][rid]["state"],"explicit-override")
        with self.assertRaises(ValueError):
            self.examine(s,r,overrides={rid:{"source_id":"s:format.demux:ff_demux","reason":"wrong direction"}})
    def test_alias_collision_and_unknown_categories(self):
        s,r=fixture()
        row=r["catalogs"]["demuxers"]["rows"][0]
        r["catalogs"]["demuxers"]["rows"].append({**row,"name":"mov","aliases":[]})
        d=self.examine(s,r); obs=d["runtime_observations"]
        self.assertEqual(obs["r:linux:demuxers:demux:mov"]["state"],"ambiguous")
        r["catalogs"]["new"]={"rows":[{**row,"name":"z","aliases":[],"direction":["new"]}],"parse_gaps":["unknown"]}
        d=self.examine(s,r,diagnostic=True)
        self.assertEqual(d["classification"],"DIAGNOSTIC_ONLY")
        self.assertGreaterEqual(d["counts"]["gaps"],3)
    def test_smoke_never_trusted(self):
        for key in ["source_version","source_sha256","observed_archive_sha256","scan_status"]:
            s,r=fixture();s[key]=None
            with self.assertRaises(ValueError): self.examine(s,r)
            self.assertTrue(self.examine(s,r,diagnostic=True)["trust_gaps"])
        for key,val in [("complete",False),("reference.version_token","9.1-dev"),("reference.digest_match",False)]:
            s,r=fixture()
            if key.startswith("reference."): r["reference"][key.split(".")[1]]=val
            else: r[key]=val
            with self.assertRaises(ValueError): self.examine(s,r)
        s,r=fixture();s["items"].pop()
        with self.assertRaises(ValueError): self.examine(s,r)
    def test_classification_and_integer_schema(self):
        s,r=fixture();r["reference"]["classification"]="UNRELATED_SMOKE_FIXTURE"
        with self.assertRaises(ValueError):self.examine(s,r)
        self.assertTrue(self.examine(s,r,diagnostic=True)["trust_gaps"])
        s,r=fixture();s["schema_version"]=True
        with self.assertRaises(ValueError):self.examine(s,r,diagnostic=True)
    def test_cli_byte_pins_and_determinism(self):
        s,r=fixture()
        with tempfile.TemporaryDirectory() as tmp:
            sp=Path(tmp)/"s";rp=Path(tmp)/"r"
            for p,x in [(sp,s),(rp,r)]: p.write_text(json.dumps(x))
            def sha(p): return hashlib.sha256(p.read_bytes()).hexdigest()
            args=["--source",str(sp),"--runtime",str(rp),"--expected-source-sha256",S,"--expected-binary-sha256",B,
                  "--expected-source-report-sha256",sha(sp),"--expected-runtime-report-sha256",sha(rp)]
            def run():
                with contextlib.redirect_stdout(io.StringIO()) as out,contextlib.redirect_stderr(io.StringIO()):
                    return m.main(args),out.getvalue()
            a=run();self.assertEqual(a[0],0);self.assertEqual(run(),a)
            args[-1]="0"*64;self.assertEqual(run(),(2,""))

if __name__=="__main__": unittest.main()
