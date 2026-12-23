"""Offline harness/collector protocol tests. No compiler is executed or certified."""
from contextlib import redirect_stdout
import importlib.util
import io
import json
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

TOOL=Path(__file__).resolve().parents[1]/"tools/qualify_core.py"
S=importlib.util.spec_from_file_location("qualify_for_fixture",TOOL)
Q=importlib.util.module_from_spec(S); S.loader.exec_module(Q)


def suite_log(plan):
    parts={}
    for key,item in plan.items():
        name=key.removeprefix("doc:")
        header=("Doc-tests "+name if key.startswith("doc:") else
                "Running "+("unittests " if "/src/" in item["entry"] else "")+
                item["entry"].split("/",2)[-1]+f" (/tmp/fixture/deps/{name}-0123abcd)")
        names=item["cases"]
        lines=[header,f"running {len(names)} tests"]
        # Synthetic libtest transcript with the exact source-planned identities.
        lines.extend(f"test {n} ... ok" for n in names)
        lines.append(f"test result: ok. {len(names)} passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0s")
        parts[key]="\n".join(lines)+"\n"
    return parts


class Harness(unittest.TestCase):
    def setUp(self):
        manifest=Q.source_manifest(Q.ROOT)
        self.plan=Q.suite_contract(Q.ROOT,manifest,"linux")
        self.parts=suite_log(self.plan)

    def verify(self,parts):
        return Q.verify_suites("".join(parts.values()),self.plan)["ok"]

    def test_source_only_cli_no_compiler_paths_and_never_qualified(self):
        r=subprocess.run([sys.executable,str(TOOL),"--source-plan","linux"],check=True,capture_output=True)
        doc=json.loads(r.stdout)
        self.assertEqual((doc["scope"],doc["result"]),("CORE_SOURCE_PLAN_ONLY","NOT_RUN"))
        self.assertEqual(doc["suite_contract"],self.plan)
        self.assertEqual(doc["collector_sha256"],Q.sha(TOOL))
        self.assertFalse(doc["release_authorized"])

    def test_complete_source_plan_including_empty_suites(self):
        self.assertTrue(self.verify(self.parts))
        self.assertEqual(len(self.plan),10)
        self.assertIn("crates/fm-core/src/lib.rs",self.plan["fm_core"]["sources"])

    def test_new_vertical_harness_is_required(self):
        self.assertIn("r01_vertical",self.plan)
        self.assertGreater(len(self.plan["r01_vertical"]["cases"]),0)
        del self.parts["r01_vertical"]
        self.assertFalse(self.verify(self.parts))

    def test_target_cfg_changes_expected_cases_not_failure_mask(self):
        plan=Q.suite_contract(Q.ROOT,Q.source_manifest(Q.ROOT),"windows")
        self.assertNotIn("file_and_mutation",plan["check_reference"]["cases"])
        self.assertIn({"name":"file_and_mutation","target_os":"linux"},plan["check_reference"]["excluded_by_target"])
        self.assertIn("file_and_mutation",self.plan["check_reference"]["cases"])

    def test_missing_empty_and_duplicate_suites_not_hidden_by_grand_total(self):
        del self.parts["doc:fm_core"]
        self.assertFalse(self.verify(self.parts))
        self.parts["duplicate"]=self.parts["doc:fm_foundation"]
        self.assertFalse(self.verify(self.parts))

    def test_harness_source_and_test_identity_checked(self):
        k="check_reference"; orig=self.parts[k]
        self.parts[k]=orig.replace("tests/check_reference.rs","tests/make_fixture.rs")
        self.assertFalse(self.verify(self.parts))
        self.parts[k]=orig.replace("file_and_mutation ... ok","unexpected ... ok")
        self.assertFalse(self.verify(self.parts))

    def test_wrong_module_same_leaf_and_correct_total_are_rejected(self):
        names=self.plan["fm_core"]["cases"]
        name="buffer::cow_tests::unique_owned_subview_preserves_address_and_source_charge"
        self.assertIn(name,names)
        self.assertIn("tests::normalizes",self.plan["fm_foundation"]["cases"])
        self.assertTrue(any(x.startswith("fixture::tests::") for x in self.plan["fm_foundation"]["cases"]))
        orig=self.parts["fm_core"]
        self.parts["fm_core"]=orig.replace(name,"other::cow_tests::"+name.rsplit("::",1)[1])
        self.assertFalse(self.verify(self.parts))
        self.parts["fm_core"]=orig
        self.parts["check_reference"]=self.parts["check_reference"].replace(
            "test file_and_mutation ... ok","test bogus::file_and_mutation ... ok")
        self.assertFalse(self.verify(self.parts))

    def test_entry_point_exit_zero_command_missing_empty_suite_is_blocked(self):
        del self.parts["doc:fm_core"]
        logs={"rustc-host":"host: x86_64-unknown-linux-gnu","target-cfg":'target_os="linux"',
              "workspace-test":"".join(self.parts.values())}
        def fixture_run(name,argv,out,env,timeout):
            log=out/(name+".log")
            log.write_text(logs.get(name,name.split("-")[0]+" "+Q.VERSION)+"\n",encoding="utf-8")
            return dict(name=name,status="PASS",log=log.name,exit_code=0,sha256=Q.sha(log))
        with tempfile.TemporaryDirectory() as d:
            out=Path(d)/"result";exe=str(Path(sys.executable).resolve())
            args=[str(TOOL),"--cargo",exe,"--rustc",exe,"--rustdoc",exe,"--out",str(out)]
            with patch.object(Q,"run",fixture_run), patch.object(sys,"argv",args), redirect_stdout(io.StringIO()):
                self.assertEqual(Q.main(),1)
            report=json.loads((out/"report.json").read_bytes())
            self.assertEqual(report["result"],"BLOCKED")
            self.assertIn("missing harness: doc:fm_core",report["suite_check"]["issues"])
            self.assertFalse(report["release_authorized"])

if __name__=="__main__": unittest.main()
