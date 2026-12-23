"""Unit checks for the evidence collector, not an actual cargo execution."""
import importlib.util
from pathlib import Path
import tempfile
import unittest

P = Path(__file__).resolve().parents[1] / "tools/qualify_core.py"
S = importlib.util.spec_from_file_location("qualify_core", P)
M = importlib.util.module_from_spec(S)
S.loader.exec_module(M)

class Collector(unittest.TestCase):
    def test_exact_pinned_version(self):
        with tempfile.TemporaryDirectory() as d:
            out=Path(d); log=out/"v.log"
            record={"status":"PASS","log":"v.log"}
            for text,want in [("cargo 1.85.1 (fixture)\n",True),
                              ("cargo 1.85.10\n",False),
                              ("cargo 1.85.0\n",False),
                              ("other cargo 1.85.1\n",False)]:
                log.write_text(text)
                self.assertEqual(M.exact_version(record,out,"cargo"),want)
            record["status"]="FAIL"
            log.write_text("cargo 1.85.1\n")
            self.assertFalse(M.exact_version(record,out,"cargo"))

    def test_harness_counts_reject_empty_and_filtered(self):
        def row(n,ignored=0,filtered=0):
            return f"test result: ok. {n} passed; 0 failed; {ignored} ignored; 0 measured; {filtered} filtered out; finished in 0.00s\n"
        self.assertEqual(M.harness_counts("runner exit 0")["all_unfiltered"],False)
        self.assertEqual(M.harness_counts(row(5)+row(3))["passed"],8)
        self.assertTrue(M.harness_counts(row(5)+row(3))["all_unfiltered"])
        self.assertFalse(M.harness_counts(row(5,ignored=1))["all_unfiltered"])
        self.assertFalse(M.harness_counts(row(5,filtered=1))["all_unfiltered"])

    def test_manifest_tracks_lock_and_source_changes(self):
        with tempfile.TemporaryDirectory() as d:
            r=Path(d)
            for n in ("Cargo.toml","Cargo.lock","rust-toolchain.toml"):
                (r/n).write_text(n)
            for name in ("fm-core","fm-foundation"):
                base=r/"crates"/name
                (base/"src").mkdir(parents=True)
                (base/"Cargo.toml").write_text(name)
                (base/"src"/"lib.rs").write_text("source")
            before=M.source_manifest(r)
            (r/"crates/fm-core/src/lib.rs").write_text("changed")
            after=M.source_manifest(r)
            self.assertNotEqual(before,after)
            self.assertEqual(set(before),set(after))
            (r/"Cargo.lock").unlink()
            with self.assertRaises(ValueError):
                M.source_manifest(r)

if __name__=="__main__":
    unittest.main()
