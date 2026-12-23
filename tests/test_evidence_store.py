import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest

TOOL=Path(__file__).resolve().parents[1]/'tools/evidence_store.py'
def sha(data): return hashlib.sha256(data).hexdigest()

@unittest.skipUnless(os.name=='posix','POSIX dirfd contract')
class Staging(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory();self.addCleanup(tmp.cleanup);self.root=Path(tmp.name)
        self.store=self.root/'objects';self.store.mkdir(mode=0o700);self.a=self.root/'private-sample-file';self.a.write_bytes(b'local sample')
        self.b=self.root/'private-log';self.b.write_bytes(b'log\n');self.h=sha(self.a.read_bytes());self.l=sha(self.b.read_bytes())
    def call(self,args,expected):
        r=subprocess.run([sys.executable,str(TOOL),'--store',str(self.store),*map(str,args)],capture_output=True,check=False)
        self.assertEqual(r.returncode,expected,(r.stdout,r.stderr));self.assertEqual(r.stdout.count(b'\n'),1);self.assertNotIn(str(self.root).encode(),r.stdout);return json.loads(r.stdout)
    def test_roundtrip_idempotent_order_independent(self):
        a=['--add','snapshot',self.h,self.a];b=['--add','raw-log',self.l,self.b]
        x=self.call(a+b,0);inode=(self.store/self.h).stat().st_ino;y=self.call(b+a,0);self.assertEqual(x,y);self.assertEqual((self.store/self.h).stat().st_ino,inode)
        self.assertEqual((self.store/self.h).read_bytes(),self.a.read_bytes());manifest=(self.store/x['manifest_sha256']).read_bytes();self.assertEqual(sha(manifest),x['manifest_sha256']);self.assertEqual(json.loads(manifest),x['manifest']);self.assertNotIn(self.a.name.encode(),manifest);self.assertEqual(len(list(self.store.iterdir())),3)
    def test_second_hash_mismatch_publishes_nothing(self):
        self.call(['--add','snapshot',self.h,self.a,'--add','raw-log','0'*64,self.b],2);self.assertFalse(list(self.store.iterdir()))
    def test_different_existing_object_never_overwritten(self):
        target=self.store/self.h;bad=b'X'*self.a.stat().st_size;target.write_bytes(bad);result=self.call(['--add','snapshot',self.h,self.a],2);self.assertEqual(result['error'],'object_conflict');self.assertEqual(target.read_bytes(),bad);self.assertEqual(list(self.store.iterdir()),[target])
    def test_symlink_to_private_input_rejected(self):
        link=self.root/'link';link.symlink_to(self.a);self.call(['--add','snapshot',self.h,link],1);self.assertFalse(list(self.store.iterdir()))
    def test_non_owned_mode(self):
        self.store.chmod(0o755);self.call(['--add','snapshot',self.h,self.a],2)
    def test_unknown_role_duplicate_and_empty_archive(self):
        self.call(['--add','other',self.h,self.a],2);a=['--add','snapshot',self.h,self.a];self.call(a+a,2);self.b.write_bytes(b'');self.call(['--add','reference-archive',sha(b''),self.b],2)
    def test_empty_raw_log(self):
        self.b.write_bytes(b'');self.call(['--add','raw-log','0'*64,self.b],2);self.assertFalse(list(self.store.iterdir()));x=self.call(['--add','raw-log',sha(b''),self.b],0);self.assertEqual(x['manifest']['entries'][0]['bytes'],0);self.assertEqual((self.store/sha(b'')).read_bytes(),b'')
    def test_roles_do_not_verify_semantics(self):
        for role in ('reference-lock','static-inventory','build-provenance','reconciliation-index','candidate-manifest','qualification-report','frozen-denominator','candidate-matrix','benchmark-report'):
            with self.subTest(role=role):
                out=self.call(['--add',role,self.h,self.a],0);self.assertEqual(out['manifest']['entries'][0]['role'],role)
    def test_existing_owner_writable_rejected(self):
        target=self.store/self.h;target.write_bytes(self.a.read_bytes());target.chmod(0o600)
        self.call(['--add','snapshot',self.h,self.a],2)
        self.assertEqual(list(self.store.iterdir()),[target])
    def test_late_conflict_no_committed_manifest(self):
        bad=self.store/self.l;bad.write_bytes(b'wrong')
        self.call(['--add','snapshot',self.h,self.a,'--add','raw-log',self.l,self.b],2)
        self.assertEqual({p.name for p in self.store.iterdir()},{self.h,self.l})
        self.assertEqual(bad.read_bytes(),b'wrong')
    def test_no_follow_existing_object(self):
        target=self.store/self.h;target.symlink_to(self.a);self.call(['--add','snapshot',self.h,self.a],1);self.assertTrue(target.is_symlink());self.assertEqual(sha(self.a.read_bytes()),self.h)
    def test_count_and_size_limits(self):
        self.call(['--add','snapshot',self.h,self.a]*33,2)
        with self.b.open('wb') as f: f.truncate(256*1024**2+1)
        self.call(['--add','raw-log',self.l,self.b],2);self.assertFalse(list(self.store.iterdir()))
    def test_empty_cli_is_json(self):
        self.assertEqual(self.call([],2)['error'],'invalid_arguments')

if __name__=='__main__': unittest.main()
