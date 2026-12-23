"""Small local Git/archive fixtures; no signing, upstream repository or network."""
import io
import json
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import unittest
from unittest.mock import patch
from tools import reference_revision as rr


class LockTests(unittest.TestCase):
    def test_bad_lock_or_mismatched_bytes_stop_before_git(self):
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp)
            (p / "input").write_bytes(b"not ffmpeg")
            lock = p / "lock"
            lock.write_text("{}")
            with self.assertRaisesRegex(ValueError, "lock does not name"):
                rr.verify(p / "input", lock, p / "absent-repo")
            lock.write_text(json.dumps({
                "schema_version": 1, "status": "SOURCE_VERIFIED", "release": rr.rf.RELEASE,
                "primary_fingerprint": rr.rf.PIN, "source_sha256": rr.ARCHIVE_SHA256,
                "archive_url": rr.rf.ORIGIN + "releases/" + rr.rf.ARCHIVE,
            }))
            with self.assertRaisesRegex(ValueError, "archive does not match"):
                rr.verify(p / "input", lock, p / "absent-repo")


@unittest.skipUnless(shutil.which("git"), "requires Git")
class Fixture(unittest.TestCase):
    def test_bytes_modes_and_exact_export_exclusions(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(rr, "EXCLUSIONS", {".gitignore"}):
            p = Path(tmp)
            repo = p / "repo"
            repo.mkdir()
            env = {"PATH": rr.os.defpath, "HOME": str(p), "GIT_CONFIG_NOSYSTEM": "1"}
            def git(*args):
                subprocess.run(["git", "-C", str(repo), "-c", "user.name=local fixture",
                                "-c", "user.email=fixture@localhost", *args],
                               env=env, check=True, capture_output=True, timeout=15)
            git("init", "--quiet")
            (repo / ".gitignore").write_bytes(b"")
            (repo / "src").write_bytes(b"data")
            git("add", "src", ".gitignore")
            git("commit", "-qm", "fixture")
            git("tag", "-a", "n9.1", "-m", "fixture")
            def compare(content=b"data", version=b"9.1\n", mode=0o644, extra=False):
                with tempfile.TemporaryDirectory(dir=p) as temp:
                    here = Path(temp)
                    root = here / rr.rf.ROOT
                    root.mkdir()
                    entries = [("src", content, mode), ("FF_VERSION", version, 0o644)]
                    if extra:
                        entries.append(("other/.gitignore", b"", 0o644))
                    with tarfile.open(here / "archive.tar", "w") as tar:
                        for name, payload, perms in entries:
                            m = tarfile.TarInfo(rr.rf.ROOT + "/" + name)
                            m.size, m.mode = len(payload), perms
                            tar.addfile(m, io.BytesIO(payload))
                            path = root / name
                            path.parent.mkdir(parents=True, exist_ok=True)
                            path.write_bytes(payload)
                    return rr.correlate(repo, here / "archive.tar", root)
            info = compare()
            self.assertEqual(info["matching_files"], 1)
            self.assertFalse(info["tag_signature_verified"])
            for kw, error in [
                ({"content": b"DATA"}, "blob content"),
                ({"version": b"9.0\n"}, "generated FF_VERSION"),
                ({"mode": 0o755}, "mode mismatch"),
                ({"extra": True}, "membership difference"),
            ]:
                with self.subTest(kw=kw), self.assertRaisesRegex(ValueError, error):
                    compare(**kw)
