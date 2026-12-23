import importlib.util
import sys
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from unittest.mock import patch

s=importlib.util.spec_from_file_location("snapshot",Path(__file__).resolve().parents[1]/"tools/reference_snapshot.py")
m=importlib.util.module_from_spec(s)
s.loader.exec_module(m)

class SnapshotTests(unittest.TestCase):
    def test_aliases_flags_and_unparsed(self):
        rows,gaps=m.parse("formats",b"Formats:\n D.. = Demuxer\n ---\n D d x,y  xyz\n  E  x  abc\n ?? unknown\n")
        self.assertEqual(len(gaps),1)
        self.assertEqual([(r["name"],r["aliases"],r["direction"]) for r in rows],[("x",["y"],["demux"]),("x",[],["mux"])])
    def test_protocol(self):
        r,g=m.parse("protocols",b"Supported file protocols:\nInput:\n file\nOutput:\n file\n")
        self.assertFalse(g)
        self.assertEqual([x["direction"] for x in r],[["input"],["output"]])
        self.assertTrue(m.parse("protocols",b"Input:\n file\n")[1])
    def test_filter(self):
        r,g=m.parse("filters",b"Filters:\n  T.. = Timeline support\n | = Source or sink filter\n T.C fx V->V  desc\n")
        self.assertEqual([x["name"] for x in r],["fx"])
        self.assertFalse(g)
        self.assertFalse(m.help_ok("encoder",b"Codec 'foo' is not recognized by FFmpeg.","foo"))
    def test_filter_two_flags_and_exact_pad_grammar(self):
        data=b"Filters:\n T.. = Timeline support\n .S. = Slice threading\n  ------\n TS aap AA->A desc\n .. empty |->N source\n .S sink V->| sink\n"
        rows,gaps=m.parse('filters',data)
        self.assertEqual(gaps,[])
        self.assertEqual([x['flags'] for x in rows],['TS','..','.S'])
        self.assertEqual([x['description'] for x in rows],['AA->A desc','|->N source','V->| sink'])
        for bad in [b" ST x A->A y", b" TQ x A->A y", b" .. x foo->bar y",
                    b" .. x NN->A y",b" .. x V-> y",b" ..C x A->A y",b" X = new legend"]:
            self.assertTrue(m.parse('filters',data+bad+b"\n")[1],bad)

    def test_only_exact_hwaccel_empty_emission_is_empty(self):
        for sep in (b'\n',b'\r\n'):
            self.assertEqual(m.parse('hwaccels',b'Hardware acceleration methods:'+2*sep),([],[]))
        for bad in [b'',b'Hardware acceleration methods:',b'Hardware acceleration methods:\n',
                    b'warning\nHardware acceleration methods:\n\n', b'Hardware acceleration methods:\n ?\n']:
            self.assertTrue(m.parse('hwaccels',bad)[1],bad)
        self.assertTrue(m.parse('filters',b'Filters:\n\n')[1])

    def test_protocol_confirmed_class_alias_is_not_universal_case_fold(self):
        self.assertTrue(m.help_ok('protocol',b'Async AVOptions:\n','async'))
        self.assertFalse(m.help_ok('protocol',b'Async AVOptions:\n','async',version='7.1.6'))
        self.assertFalse(m.help_ok('protocol',b'ASYNC AVOptions:\n','async'))
        self.assertFalse(m.help_ok('protocol',b'File AVOptions:\n','file'))
        self.assertFalse(m.help_ok('protocol',b"Unknown protocol 'data'.\n",'data'))
    def test_help_identity(self):
        self.assertTrue(m.help_ok("encoder",b"Encoder aac [AAC]:","aac"))
        self.assertFalse(m.help_ok("encoder",b"Encoder other [Other]:","aac"))
        self.assertTrue(m.help_ok("demuxer",b"Demuxer mov,mp4 [MOV]:","mov",["mp4"]))
        self.assertFalse(m.help_ok("protocol",b"file AVOptions:","http"))
    def test_bounds(self):
        self.assertEqual(m.capture([sys.executable,"-c","print(1)"],4,1024),("ok",0,b"1\n",b""))
        state,rc,out,err=m.capture([sys.executable,"-c","print('x'*100000)"],4,2048)
        self.assertEqual(state,"output-limit")
        self.assertLessEqual(len(out)+len(err),2048)
        self.assertEqual(m.capture([sys.executable,"-c","import time;time.sleep(3)"],0.1,1024)[0],"timeout")
    def test_wrong_version_rejected(self):
        import json
        for label in (b"7.1.6",b"9.1.1",b"9.10",b"9.1-dev"):
            with TemporaryDirectory() as d,patch.object(m,"capture",return_value=("ok",0,b"ffmpeg version "+label+b" test\n",b"")),patch.object(sys,"argv",["reference_snapshot.py","--binary",sys.executable,"--output",d+"/out","--profile","test"]):
                self.assertEqual(m.main(),3)
                x=json.loads((Path(d)/"out/snapshot.json").read_text())
                self.assertFalse(x["complete"])
                self.assertEqual(len(x["commands"]),1)
    def test_digest_mismatch_never_executes(self):
        import json
        with TemporaryDirectory() as d,patch.object(m,"capture",side_effect=AssertionError),patch.object(sys,"argv",["reference_snapshot.py","--binary",sys.executable,"--output",d+"/out","--profile","test","--expected-binary-sha256","0"*64]):
            self.assertEqual(m.main(),3)
            x=json.loads((Path(d)/"out/snapshot.json").read_text())
            self.assertEqual(x["commands"],[])
            self.assertFalse(x["reference"]["digest_match"])

if __name__=="__main__":
    unittest.main()
