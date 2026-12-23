import io
from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
import sys
import unittest
from unittest.mock import patch
import wave
from tools import reference_bench as b

class BenchTests(unittest.TestCase):
    def test_hash_count_and_format(self):
        src,y=b.fixture();self.assertEqual(b.digest(src),b.INPUT_SHA);self.assertEqual(b.digest(y),b.U8_SHA)
        with wave.open(io.BytesIO(src)) as w:self.assertEqual((w.getnchannels(),w.getframerate(),w.getnframes(),w.getsampwidth()),(2,48000,48000,2))
        self.assertEqual(len(y),96000)
    def test_comparator_rejects_bad_sample_and_length(self):
        src,y=b.fixture()
        with TemporaryDirectory() as d:
            p=Path(d)/'own.wav'
            for pcm in (y,y[:-2],bytes([y[0]^1])+y[1:]):
                with wave.open(str(p),'wb') as w:w.setparams((2,1,48000,0,'NONE',''));w.writeframes(pcm)
                if pcm==y:self.assertEqual(b.verify_output(p,y)['pcm_sha256'],b.U8_SHA)
                else:
                    with self.assertRaises(ValueError):b.verify_output(p,y)
    def args(self,d,expected):return SimpleNamespace(binary=sys.executable,output=str(Path(d)/'new'),expected_binary_sha256=expected,allow_mismatch_smoke=False,fixture_tool=None,fixture_tool_sha256=None)
    def test_wrong_digest_prevents_execution(self):
        with TemporaryDirectory() as d,patch.object(b,'capture',side_effect=AssertionError):
            r=b.run(self.args(d,'0'*64));self.assertFalse(r['verified_target_measurement']);self.assertEqual(r['runs'],[])
    def test_patch_or_dev_suffix_does_not_match(self):
        for token in ('9.1.1','9.1-dev','7.1.6'):
            with TemporaryDirectory() as d,patch.object(b,'capture',return_value=('ok',0,('ffmpeg version '+token+' copy\n').encode(),b'')) as mock:
                r=b.run(self.args(d,b.binary_hash(Path(sys.executable))));self.assertEqual(mock.call_count,1);self.assertEqual(r['result'],'NOT_RUN')
    def test_unrelated_smoke_can_never_be_target(self):
        _,y=b.fixture()
        def fake(argv,seconds,limit):
            if argv[-1]=='-version':return 'ok',0,b'ffmpeg version 7.1.6 test',b''
            if argv[-1]=='-buildconf':return 'ok',0,b'configuration: test',b''
            with wave.open(str(argv[-1]),'wb') as w:w.setparams((2,1,48000,0,'NONE',''));w.writeframes(y)
            return 'ok',0,b'',b''
        with TemporaryDirectory() as d,patch.object(b,'capture',side_effect=fake),patch.object(b,'convert',side_effect=lambda argv:(fake(argv,5,0),1000000)[1]):
            a=self.args(d,b.binary_hash(Path(sys.executable)));a.allow_mismatch_smoke=True;r=b.run(a)
            self.assertEqual((r['result'],len(r['runs']),r['verified_target_measurement']),('PASS',11,False))
            self.assertEqual(r['classification'],'UNRELATED_SMOKE_FIXTURE')
