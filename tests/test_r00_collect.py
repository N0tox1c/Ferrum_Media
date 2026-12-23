from pathlib import Path
from tempfile import TemporaryDirectory
from types import SimpleNamespace
from unittest.mock import patch
import unittest
from tools import r00_collect as m
class CollectTests(unittest.TestCase):
    def test_missing_source_stops_before_runtime(self):
        with TemporaryDirectory() as td,patch.object(m.reference_snapshot,'snapshot',side_effect=AssertionError):
            a=SimpleNamespace(inputs=td,binary='/usr/bin/ffmpeg',binary_sha256='0'*64,profile='test',output=str(Path(td)/'result'),total_seconds=1)
            report=m.collect(a)
            self.assertEqual(report['collection_outcome'],'BLOCKED');self.assertEqual(report['stages'],[dict(name='collection',status='BLOCKED')])
            self.assertFalse(report['inventory_locked']);self.assertFalse(report['release_authorized'])
            self.assertTrue((Path(a.output)/'collection.json').is_file())
            self.assertFalse((Path(a.output)/'runtime').exists())
    def test_existing_output_refuses(self):
        with TemporaryDirectory() as td:
            a=SimpleNamespace(output=td)
            with self.assertRaises(FileExistsError): m.collect(a)
    def test_synthetic_collection_preserves_draft_and_objects(self):
        import hashlib,io,json,tarfile
        def sha(data): return hashlib.sha256(data).hexdigest()
        with TemporaryDirectory() as td:
            root=Path(td); inputs=root/'inputs';inputs.mkdir()
            archive=inputs/m.reference_fetch.ARCHIVE
            with tarfile.open(archive,mode='w:xz') as tf:
                data=b'9.1\n';entry=tarfile.TarInfo('ffmpeg-9.1/VERSION');entry.size=len(data);tf.addfile(entry,io.BytesIO(data))
            (inputs/m.reference_fetch.SIGNATURE).write_bytes(b'synthetic non-signature')
            (inputs/m.reference_fetch.KEY).write_bytes(b'synthetic non-key')
            def fake_materialize(src,out):
                out.mkdir()
                m.save(out/'reference.lock.json',dict(status='SOURCE_VERIFIED',source_sha256=sha(archive.read_bytes()),
                    signature_sha256=sha((inputs/m.reference_fetch.SIGNATURE).read_bytes()),key_sha256=sha((inputs/m.reference_fetch.KEY).read_bytes())))
            def fake_snapshot(a):
                out=Path(a.output);out.mkdir();(out/'raw').mkdir();(out/'raw/log').write_bytes(b'')
                s=dict(schema_version=1,complete=False,profile={'label':'test'},reference={'classification':'EXACT_LABEL_ONLY','expected_version':'9.1','version_token':'9.1','binary_sha256':a.expected_binary_sha256},
                    issues=['synthetic incomplete'],catalogs={},commands=[{'stdout':{'path':'raw/log','sha256':sha(b'')},'stderr':{'path':'raw/log','sha256':sha(b'')}}])
                m.save(out/'snapshot.json',s);return s
            a=SimpleNamespace(inputs=str(inputs),binary='/usr/bin/ffmpeg',binary_sha256='0'*64,profile='test',output=str(root/'result'),total_seconds=1)
            with patch.object(m.reference_fetch,'materialize',side_effect=fake_materialize),patch.object(m.reference_snapshot,'snapshot',side_effect=fake_snapshot):
                report=m.collect(a)
            out=Path(a.output)
            self.assertEqual(report['stages'][-1]['status'],'STAGED')
            self.assertEqual(report['status'],'PARTIAL');self.assertEqual(report['collection_outcome'],'STAGED');self.assertFalse(report['inventory_locked'])
            draft=json.loads((out/'draft.json').read_bytes());self.assertEqual(draft['classification'],'DIAGNOSTIC_ONLY')
            self.assertFalse(draft['complete']);self.assertEqual((out/'objects'/sha(b'')).read_bytes(),b'')
            self.assertTrue(report['object_manifests'])
    def test_cli_reports_blocked_exit_two(self):
        import contextlib,io,json
        with TemporaryDirectory() as td,contextlib.redirect_stdout(io.StringIO()) as stdout:
            rc=m.main(['--inputs',td,'--binary','/usr/bin/ffmpeg','--binary-sha256','0'*64,'--profile','fixture','--output',str(Path(td)/'result')])
            self.assertEqual(rc,2);self.assertEqual(json.loads(stdout.getvalue())['collection_outcome'],'BLOCKED')
