from pathlib import Path
import copy, hashlib, json, shutil, subprocess, sys, tempfile, unittest
sys.path.insert(0,str(Path(__file__).resolve().parents[1]/'tools'))
from reference_snapshot import parse as parse_listing
ROOT=Path(__file__).resolve().parents[1]
SHA,REV='1'*40,'2'*40
FAMS='utility codec parser bsf format io protocol filter dsp device hw cli probe play sdk abi platform'.split()
def data(x): return json.dumps(x,sort_keys=True).encode()
class GateTests(unittest.TestCase):
    def put(self,x):
        raw=x if isinstance(x,bytes) else data(x)
        h=hashlib.sha256(raw).hexdigest();(self.obj/h).write_bytes(raw);return h
    def ev(self,s,p,cases,**kw):
        r=dict(kind='qualification-v1',subject=s,platform=p,reviewer='fixture QA',candidate_sha=SHA,inventory_sha256=self.pin,check_result='PASS',checks=dict.fromkeys(cases,'PASS'),**kw)
        return dict(report_sha=self.put(r),check_result='PASS',required_checks_pass=True,platform=p,reviewer='fixture QA',candidate_sha=SHA)
    def setUp(self):
        tmp=tempfile.TemporaryDirectory();self.addCleanup(tmp.cleanup);self.root=Path(tmp.name);self.obj=self.root/'obj';self.obj.mkdir()
        (self.root/'compat').mkdir();(self.root/'docs/architecture').mkdir(parents=True)
        shutil.copy(ROOT/'docs/architecture/REQUIREMENTS.md',self.root/'docs/architecture')
        self.g=json.loads((ROOT/'compat/release-gates.json').read_bytes());self.g['document_status']='QUALIFICATION'
        self.g['reference'].update(inventory_locked=True,revision=REV,source_sha256=self.put(b'fixture archive'))
        source_sha=self.g['reference']['source_sha256']
        reference_lock=dict(status='SOURCE_VERIFIED',release='9.1',source_sha256=source_sha,git_revision=REV,primary_fingerprint='FCF986EA15E6E293A5644F10B4322F04D67658D8',signing_fingerprint='A'*40,signature_sha256=self.put(b'fixture signature'),key_sha256=self.put(b'fixture key'))
        (self.root/'compat/reference.lock.json').write_bytes(data(reference_lock))
        self.lock=dict(kind='frozen-denominator-v1',reference_revision=REV,source_sha256=source_sha,reference_lock_sha256=self.put(reference_lock),profiles=[],rows=[])
        systems=['windows','linux','macos','android','ios']
        for i,k in enumerate(FAMS):
            p=systems[i%5];self.lock['rows'].append(dict(id=k,reference='FFmpeg-9.1',reference_revision=REV,reference_build_profile=p,family=k,name=k,operation='op',variant='base',target='target-'+p,provider='native-rust',required=True,comparator='exact',case_ids=['pos','neg'],gate='R01'))
        for p in systems:
            bd=self.put(('fixture binary '+p).encode())
            profile=dict(id=p,system=p,target='target-'+p,binary_sha256=bd,capture_host_os=p,capture_host_machine='fixture-machine',build_provenance_sha256=self.put(dict(kind='reference-build-provenance-v1',release='9.1',profile=p,target='target-'+p,reference_revision=REV,source_sha256=source_sha,binary_sha256=bd,capture_host_os=p,capture_host_machine='fixture-machine',execution_kind='native')))
            ids=[r['id'] for r in self.lock['rows'] if r['reference_build_profile']==p]
            for k in ('source','static','runtime'):
                if k == 'runtime':
                    raw_lists={
                        'encoders':b'Encoders:\n V..... fixture alias\n',
                        'decoders':b'Decoders:\n V..... fixture alias\n',
                        'muxers':b'Formats:\n E fixture alias\n',
                        'demuxers':b'Formats:\n D fixture alias\n',
                        'formats':b'Formats:\n DE fixture alias\n',
                        'codecs':b'Codecs:\n DEV... fixture alias\n',
                        'filters':b'Filters:\n T.C fixture V->V desc\n',
                        'bsfs':b'Bitstream filters:\nfixture\n',
                        'protocols':b'Supported file protocols:\nInput:\nfixture\nOutput:\nfixture\n',
                        'devices':b'Devices:\n DE fixture alias\n',
                        'hwaccels':b'Hardware acceleration methods:\nfixture\n'}
                    catalogs={c:{'rows':parse_listing(c,v)[0],'parse_gaps':[]} for c,v in raw_lists.items()}
                    components={'encoder=fixture':b'Encoder fixture [Fixture]:\n','decoder=fixture':b'Decoder fixture [Fixture]:\n','muxer=fixture':b'Muxer fixture [Fixture]:\n','demuxer=fixture':b'Demuxer fixture [Fixture]:\n','filter=fixture':b'Filter fixture\n','bsf=fixture':b'Bit stream filter fixture\n','protocol=fixture':b'fixture AVOptions:\n'}
                    command_data={**raw_lists,**components,'version':b'ffmpeg version 9.1 fixture\n','buildconf':b'configuration: fixture','full-help':b'usage: ffmpeg','pix-fmts':b'Pixel formats:','sample-fmts':b'depth','layouts':b'Individual channels:','dispositions':b'default'}
                    empty=self.put(b'')
                    commands=[dict(key=n,status='ok',returncode=0,argv=['-hide_banner','-nostdin','-h',n] if '=' in n else ['-hide_banner','-nostdin','-'+n],stdout=dict(sha256=self.put(v),bytes=len(v)),stderr=dict(sha256=empty,bytes=0)) for n,v in command_data.items()]
                    capture=self.put(dict(schema_version=1,complete=True,issues=[],profile={'label':p,'os':p,'machine':'fixture-machine'},catalogs=catalogs,reference=dict(expected_version='9.1',version_token='9.1',classification='EXACT_LABEL_ONLY',exact_version_label=True,digest_match=True,binary_unchanged=True,binary_sha256=bd,expected_binary_sha256=bd),help=dict(requested_all=True,untested=0,selectors_discovered=len(components),recognized=len(components),attempted=len(components)),commands=commands))
                else:
                    capture=self.put((k+p).encode())
                profile[k+'_index']=self.put(dict(kind=k+'-reconciliation-v1',reference_revision=REV,source_sha256=source_sha,release='9.1',profile=p,target='target-'+p,capture_sha256=capture,entries=[dict(id='obs',row_ids=ids)]))
            self.lock['profiles'].append(profile)
        self.inv=self.root/'lock.json';self.inv.write_bytes(data(self.lock));self.pin=hashlib.sha256(self.inv.read_bytes()).hexdigest()
        self.m=dict(kind='candidate-matrix-v1',candidate_sha=SHA,inventory_sha256=self.pin,rows=copy.deepcopy(self.lock['rows']))
        for row in self.m['rows']:
            row.update(status='VERIFIED',evidence=self.ev('row:'+row['id'],row['target'],row['case_ids'],reference_build_profile=row['reference_build_profile'],provider=row['provider']))
        for gate in self.g['gates']:
            need=gate['requirement_ids'] or ['legal_distribution_review','independent_review','owner_approval']
            gate.update(status='VERIFIED',evidence=self.ev('gate:'+gate['id'],'multi',need))
        self.man=dict(kind='installed-capabilities-v1',candidate_sha=SHA,inventory_sha256=self.pin,enabled_row_ids=FAMS[:])
    def cli(self,code,args=None):
        self.m['candidate_manifest_sha256']=self.put(self.man);mf=self.root/'matrix.json';mf.write_bytes(data(self.m));(self.root/'compat/release-gates.json').write_bytes(data(self.g))
        if args is None: args=['--mode','full','--inventory',str(self.inv),'--matrix',str(mf),'--candidate',SHA,'--inventory-sha256',self.pin,'--evidence-dir',str(self.obj)]
        proc=subprocess.run([sys.executable,str(ROOT/'tools/check_release.py'),'--root',str(self.root),*args],capture_output=True,text=True,check=False)
        self.assertEqual(proc.returncode,code,(proc.stdout,proc.stderr));out=json.loads(proc.stdout);self.assertFalse(out['full_ready']);self.assertFalse(out['release_authorized']);self.assertEqual(out['evidence_consistent'],code==0 and '--inventory' in args);return out
    def test_synthetic_complete_graph(self):
        res=self.cli(0);self.assertEqual(res['counts']['verified_gates'],13);self.assertEqual(res['counts']['required_rows'],len(FAMS))
    def test_open_graph(self):
        for g in self.g['gates']: g.update(status='OPEN',evidence=None)
        self.assertEqual(self.cli(0,['--mode','inspect'])['result'],'BLOCKED');self.cli(1,['--mode','full'])
    def test_missing_requirement(self):
        self.g['gates'][1]['requirement_ids'].pop();self.cli(2)
    def test_cycle(self):
        self.g['gates'][0]['depends_on']=['R12'];self.cli(2)
    def test_missing_duplicate_rows(self):
        r=self.m['rows'].pop();self.cli(2);self.m['rows'].extend([r,r]);self.cli(2)
    def test_stale_candidate(self):
        self.m['candidate_sha']='3'*40;self.cli(2)
    def test_report_mismatch(self):
        self.m['rows'][0]['evidence']['candidate_sha']='3'*40;self.cli(2)
    def test_skip_not_pass(self):
        e=self.m['rows'][0]['evidence'];r=json.loads((self.obj/e['report_sha']).read_bytes());r['checks']['neg']='NOT_RUN';e['report_sha']=self.put(r);self.cli(2)
    def test_reclassify_required(self):
        self.m['rows'][0]['required']=False;self.cli(2)
    def test_unapproved_digest(self):
        self.pin='0'*64;self.cli(2)
    def test_suppressed_feature(self):
        k=self.man['enabled_row_ids'].pop();next(r for r in self.m['rows'] if r['id']==k).update(status='OPEN',evidence=None)
        self.assertTrue(any('suppresses' in x for x in self.cli(1)['blockers']))
    def test_example_not_denominator(self):
        shutil.copy(ROOT/'compat/capability-example.json',self.inv);self.cli(2)
    def test_tampered_report(self):
        (self.obj/self.m['rows'][0]['evidence']['report_sha']).write_bytes(b'edited');self.cli(2)
    def test_wrong_archive(self):
        (self.obj/self.lock['source_sha256']).write_bytes(b'wrong');self.cli(2)
    def test_missing_runtime_index(self):
        (self.obj/self.lock['profiles'][0]['runtime_index']).unlink();self.cli(2)
    def test_owner_approval_missing(self):
        e=self.g['gates'][-1]['evidence'];r=json.loads((self.obj/e['report_sha']).read_bytes());del r['checks']['owner_approval'];e['report_sha']=self.put(r);self.cli(2)
    def test_wrong_backend(self):
        e=self.m['rows'][0]['evidence'];r=json.loads((self.obj/e['report_sha']).read_bytes());r['provider']='os';e['report_sha']=self.put(r);self.cli(2)
    def test_unknown_requirement_gate(self):
        p=self.root/'docs/architecture/REQUIREMENTS.md'
        p.write_text(p.read_text().replace('| PLAT-01 | R00 |','| PLAT-01 | R99 |'))
        self.g['gates'][0]['requirement_ids'].remove('PLAT-01')
        self.cli(2)
    def test_unverified_reference_lock(self):
        p=self.root/'compat/reference.lock.json'
        record=json.loads(p.read_bytes()); record['status']='AWAITING_VERIFIED_SOURCE'
        p.write_bytes(data(record)); self.cli(2)
    def rewrite_runtime_capture(self, edit):
        rec=json.loads((self.obj/self.lock['profiles'][0]['runtime_index']).read_bytes())
        snapshot=json.loads((self.obj/rec['capture_sha256']).read_bytes())
        edit(snapshot)
        rec['capture_sha256']=self.put(snapshot)
        self.lock['profiles'][0]['runtime_index']=self.put(rec)
        self.inv.write_bytes(data(self.lock))
        self.pin=hashlib.sha256(self.inv.read_bytes()).hexdigest()
        self.m['inventory_sha256']=self.pin
        for g in self.g['gates']:
            old=g['evidence']; report=json.loads((self.obj/old['report_sha']).read_bytes());report['inventory_sha256']=self.pin;old['report_sha']=self.put(report)
    def test_unrelated_runtime_capture(self):
        def edit(snapshot):
            snapshot['reference']['version_token']='7.1.6'
            snapshot['reference']['classification']='UNRELATED_SMOKE_FIXTURE'
        self.rewrite_runtime_capture(edit)
        self.assertTrue(any('runtime capture' in x for x in self.cli(2)['blockers']))
    def test_missing_component_help(self):
        def edit(snapshot):
            snapshot['commands']=[c for c in snapshot['commands'] if c['key']!='encoder=fixture']
        self.rewrite_runtime_capture(edit)
        self.assertTrue(any('component help command missing' in x for x in self.cli(2)['blockers']))
    def test_runtime_host_mismatch(self):
        self.rewrite_runtime_capture(lambda snapshot: snapshot['profile'].update(os='other'))
        self.assertTrue(any('profile/host mismatch' in x for x in self.cli(2)['blockers']))
    def test_bad_prerequisite(self):
        self.g['gates'][0]['status']='DONE';self.cli(2)

if __name__=='__main__': unittest.main()
