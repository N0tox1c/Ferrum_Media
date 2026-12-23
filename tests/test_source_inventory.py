import hashlib, io, json, subprocess, sys, tarfile, tempfile, unittest
from pathlib import Path
ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0,str(ROOT/'tools'))
import source_inventory as m

class SourceInventory(unittest.TestCase):
    def fixture(self):
        d={'VERSION':b'synthetic','RELEASE':b'branch-hint',m.HW:b'static const HWContextType * const hw_table[] = {\n#if CONFIG_EXAMPLE\n &ff_hwcontext_type_example,\n#endif\n NULL,\n};'}
        cfg=[]
        for p,specs in m.SPECS.items():
            lines=['/* extern const FFCodec ff_fake_decoder; */']
            for _,_,types,suf,var in specs:
                typ=types.split('|')[0]; sym='vf_example' if not suf else 'example_'+suf
                lines += ['#if CONFIG_OPTIONAL',f'extern const {typ} ff_{sym};','#endif']
                expr='find_filters_extern '+p if not suf else f'find_things_extern {suf} {typ} {p}'
                if var in ('INDEV','OUTDEV'): expr += ' '+var.lower()
                cfg.append(f'{var}_LIST=$({expr})')
            d[p]='\n'.join(lines).encode()
        d['configure']='\n'.join(cfg).encode(); return d

    def test_scoped_scan(self):
        d=self.fixture(); r=m.scan(d)
        self.assertEqual(r['issues'],[]); self.assertFalse(r['complete']); self.assertIsNone(r['source_sha256']); self.assertEqual(len(r['items']),12)
        self.assertEqual(r,m.scan(dict(reversed(d.items()))))
        self.assertEqual(next(x for x in r['items'] if x['operation']=='decode')['source'],'libavcodec/allcodecs.c:3')

    def test_branch_hint_is_not_version(self):
        d=self.fixture(); del d['VERSION']
        r=m.scan(d); self.assertIsNone(r['source_version']); self.assertEqual(r['release_branch_hint'],'branch-hint'); self.assertEqual(r['scan_status'],'partial')

    def test_authenticated_marker_requires_exact_bytes_and_exact_known_archive(self):
        pin = next(iter(m.SIGNED_RELEASE_ARCHIVES))
        d = self.fixture()
        del d['VERSION']
        d['RELEASE'] = b'9.1\n'
        r = m.scan(d,pin,pin)
        self.assertEqual((r['source_version'],r['source_version_origin'],r['issues']),
                         ('9.1','authenticated-archive:RELEASE',[]))
        self.assertIsNone(r['release_branch_hint'])
        self.assertFalse(r['complete'])
        for vp,op in [(None,None),(None,pin),(pin,None),('e'*64,'e'*64)]:
            self.assertIsNone(m.scan(d,vp,op)['source_version'])
        for bad in (b'9.1',b'9.1 \n',b'9.1.1\n'):
            self.assertIsNone(m.scan(dict(d, RELEASE=bad),pin,pin)['source_version'])
        self.assertIsNone(m.scan(dict(d,VERSION=b'9.2'),pin,pin)['source_version'])

    def test_stream_pin_covers_trailing_bytes_after_tar(self):
        with tempfile.TemporaryDirectory() as tmp:
            p = Path(tmp)/'release.tar'
            with tarfile.open(p,'w') as archive:
                t=tarfile.TarInfo('src/RELEASE'); t.size=4
                archive.addfile(t,io.BytesIO(b'9.1\n'))
            before=hashlib.sha256(p.read_bytes()).hexdigest()
            with p.open('ab') as f: f.write(b'x'*19000)
            after=hashlib.sha256(p.read_bytes()).hexdigest()
            d,verified,observed=m.read_inputs(p,after)
            self.assertEqual((verified,observed),(after,after))
            # The arbitrary archive matches the caller's own pin, but is not
            # the signed release. Its branch declaration is not authoritative.
            self.assertIsNone(m.scan(d,verified,observed)['source_version'])
            with self.assertRaisesRegex(ValueError,'sha256 mismatch'): m.read_inputs(p,before)

    def test_partial(self):
        d=self.fixture(); del d['libavcodec/parsers.c']; d['libavcodec/allcodecs.c']+=b'\nREG_CODEC(x)'; d['configure']=d['configure'].replace(b'libavfilter/allfilters.c',b'changed')
        r=m.scan(d); self.assertEqual(r['scan_status'],'partial')
        for k in ('parser.parse','filter.register','codec.decode'): self.assertEqual(r['coverage'][k]['status'],'incomplete')

    def test_cli(self):
        with tempfile.TemporaryDirectory() as tmp:
            p=Path(tmp)/'fixture.tar'
            with tarfile.open(p,'w') as archive:
                for name,data in self.fixture().items():
                    e=tarfile.TarInfo('src/'+name); e.size=len(data); archive.addfile(e,io.BytesIO(data))
            sha=hashlib.sha256(p.read_bytes()).hexdigest()
            def run(*a): return subprocess.run([sys.executable,'-B',str(ROOT/'tools/source_inventory.py'),'--source',str(p),*a],capture_output=True)
            self.assertIsNone(json.loads(run().stdout)['source_sha256']); self.assertEqual(json.loads(run('--expected-sha256',sha,'--expect-version','synthetic').stdout)['source_sha256'],sha)
            self.assertEqual(run('--expected-sha256','0'*64).returncode,1); self.assertEqual(run('--expect-version','9.1').returncode,1)
