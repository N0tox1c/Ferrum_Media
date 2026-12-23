import hashlib, io, json, lzma, shutil, subprocess, sys, tarfile, tempfile, unittest
from pathlib import Path
from unittest import mock
from tools import reference_fetch as r

TOOL = Path(r.__file__)

def archive(path, version=b'9.1', extra=(), mode='w'):
    with tarfile.open(path, mode) as tar:
        for name,data,kind in [(r.ROOT+'/RELEASE',version,tarfile.REGTYPE),(r.ROOT+'/configure',b'never executed',tarfile.REGTYPE),(r.ROOT+'/libavcodec/Makefile',b'# test',tarfile.REGTYPE),*extra]:
            info=tarfile.TarInfo(name); info.type=kind; info.size=len(data)
            tar.addfile(info,io.BytesIO(data))

class TarChecks(unittest.TestCase):
    def reject(self, extra=(), version=b'9.1'):
        with tempfile.TemporaryDirectory() as td:
            p=Path(td); archive(p/'source',version,extra)
            with self.assertRaises((r.Rejected,OSError)): r.extract_signed(p/'source',p/'output')
    def test_valid_tar_extract_without_signature_claim(self):
        with tempfile.TemporaryDirectory() as td:
            p=Path(td)
            archive(p/'source')
            r.extract_signed(p/'source',p/'output')
            self.assertEqual((p/'output'/r.ROOT/'configure').read_bytes(),b'never executed')
            self.assertFalse((p/'output'/r.ROOT/'configure').stat().st_mode & 0o111)
    def test_bad_layout(self):
        for n in ('/outside',r.ROOT+'/../outer',r.ROOT+'/a\\b','ffmpeg-9.0/a',r.ROOT+'/RELEASE'):
            with self.subTest(n=n): self.reject([(n,b'',tarfile.REGTYPE)])
    def test_links_and_devices(self):
        for kind in (tarfile.SYMTYPE,tarfile.LNKTYPE,tarfile.FIFOTYPE,tarfile.CHRTYPE):
            with self.subTest(kind=kind): self.reject([(r.ROOT+'/special',b'',kind)])
    def test_other_release(self): self.reject(version=b'9.0')
    def test_conflicting_optional_version_is_rejected(self):
        self.reject([(r.ROOT+'/VERSION',b'9.0',tarfile.REGTYPE)])
    def test_cli_and_existing_output(self):
        with tempfile.TemporaryDirectory() as td:
            p=Path(td)
            for out in (p,p/'missing'):
                x=subprocess.run([sys.executable,str(TOOL),'--inputs',td,'--out',str(out)],capture_output=True)
                self.assertEqual(x.returncode,1); self.assertIn(b'reference rejected:',x.stderr)
            self.assertFalse((p/'missing').exists())
    def test_xz_limit(self):
        with tempfile.TemporaryDirectory() as td:
            p=Path(td)
            for i,data in enumerate((lzma.compress(b'a'*99),lzma.compress(b'z')+b'bad',lzma.compress(b'z')[:-5])):
                (p/'in').write_bytes(data)
                with mock.patch.object(r,'MAX_TAR',64), self.assertRaises((ValueError,lzma.LZMAError)): r.unpack_xz(p/'in',p/str(i))
    def test_status_exactness(self):
        def status(fpr,rc=0,extra='',primary=None):
            return subprocess.CompletedProcess([],rc,f'[GNUPG:] VALIDSIG {fpr} 2026-12-22 1700000000 0 4 0 22 8 00 {primary or fpr}\n'+extra)
        self.assertEqual(r.signer_from_status(status('A'*40,primary=r.PIN)),'A'*40)
        for x in (status('A'*40),status(r.PIN,1),status(r.PIN,extra='[GNUPG:] REVKEYSIG X user\n'),status(r.PIN,extra=status(r.PIN).stdout)):
            with self.assertRaises(r.Rejected): r.signer_from_status(x)

@unittest.skipUnless(shutil.which('gpg'),'requires GnuPG')
class SignedFixture(unittest.TestCase):
    def test_verify_tamper_and_pin(self):
        with tempfile.TemporaryDirectory() as td:
            p=Path(td); home=p/'signer'; home.mkdir(mode=0o700); source=p/'inputs'; source.mkdir()
            g=['gpg','--no-options','--batch','--homedir',str(home),'--pinentry-mode','loopback','--passphrase','']
            def run(args): return subprocess.run(g+args,check=True,capture_output=True,timeout=60).stdout
            try:
                run(['--quick-generate-key','Local R00 test','ed25519','sign','1d'])
                pin=next(x.split(':')[9] for x in run(['--with-colons','--list-keys']).decode().splitlines() if x.startswith('fpr:'))
                (source/r.KEY).write_bytes(run(['--armor','--export',pin])); archive(source/r.ARCHIVE,mode='w:xz')
                run(['--armor','--detach-sign','--output',str(source/r.SIGNATURE),str(source/r.ARCHIVE)])
                with self.assertRaises(r.Rejected): r.materialize(source,p/'official')
                self.assertFalse((p/'official').exists())
                with mock.patch.object(r,'PIN',pin):
                    r.materialize(source,p/'verified')
                    lock=json.loads((p/'verified/reference.lock.json').read_text()); self.assertFalse(lock['inventory_locked'])
                    self.assertEqual(lock['source_sha256'],hashlib.sha256((source/r.ARCHIVE).read_bytes()).hexdigest())
                    self.assertEqual((p/'verified'/r.ROOT/'configure').read_text(),'never executed')
                    with (source/r.ARCHIVE).open('ab') as f: f.write(b'alteration')
                    with self.assertRaises(r.Rejected): r.materialize(source,p/'tampered')
                    self.assertFalse((p/'tampered').exists())
            finally: subprocess.run(['gpgconf','--homedir',str(home),'--kill','gpg-agent'],capture_output=True,timeout=20)
