"""Wave81: exact scalar-only package and predecessor lock verification."""
from hashlib import sha256
import difflib,json,tomllib

def verify_wave81_sbc(root,base,packages):
 def must(ok,msg):
  if not ok: raise SystemExit(msg)
 def h(p):return sha256(p.read_bytes()).hexdigest()
 def sh(t):return sha256(t.encode()).hexdigest()
 def diff(a,b,p):return ''.join(difflib.unified_diff(a.splitlines(True),b.splitlines(True),fromfile='a/'+p,tofile='b/'+p))
 lock=(root/'Cargo.lock').read_text()
 block='[[package]]\nname = "nanoaudio-core"\nversion = "0.1.0"\n\n[[package]]\nname = "nanoaudio-sbc"\nversion = "0.1.0"\ndependencies = [\n "nanoaudio-core",\n]\n\n'
 edges=' "nanoaudio-core",\n "nanoaudio-sbc",\n'
 must(lock.count(block)==lock.count(edges)==1,'Wave81 exact two local rows/two root edges')
 prior=lock.replace(block,'',1).replace(edges,'',1)
 must(sh(prior)=='a5cd47690697249c029aadbdb3a7b136e50133b5c22cd3d7be06d4f19d4a8667','Wave81 exact predecessor lock SHA')
 d=base/'wave81-cargo-lock.strict.diff'
 must(d.read_text()==diff(prior,lock,'Cargo.lock'),'Wave81 exact lock diff')
 cargo=tomllib.loads((root/'Cargo.toml').read_text())
 for name,paths in [('nanoaudio-core',['Cargo.toml']),('nanoaudio-sbc',['Cargo.toml','src/lib.rs'])]:
  r=json.loads((base/f'wave81-{name}-patch.json').read_text())
  i=base/f'wave81-{name}-index.json'; idx=json.loads(i.read_text())
  row=next(x for x in packages if (x['name'],x['version'])==(name,'0.1.0'))
  v=root/'vendor'/(name+'-0.1.0');p=root/'patches'/name
  must((r['name'],r['version'],r['license'],r['declared_rust_version'],r['local_scalar_rust_version'])==(name,'0.1.0','MIT','1.89','1.85'),'Wave81 receipt identity')
  must(h(i)==r['index_receipt_sha256'] and (idx['name'],idx['vers'],idx['cksum'],idx['yanked'],idx['rust_version'])==(name,'0.1.0',r['archive_sha256'],False,'1.89'),'Wave81 official index')
  must(not row['locked_registry'] and row['license']=='MIT' and row['registry_archive_sha256']==r['archive_sha256'] and h(v/'.cargo-checksum.json')==row['vendor_manifest_sha256']==r['vendor_manifest_sha256'],'Wave81 pristine provenance')
  must(sh(lock)==r['lock_sha256'] and sh(prior)==r['prior_lock_sha256'] and h(d)==r['lock_delta_sha256'],'Wave81 lock receipt')
  must(cargo['dependencies'][name]=={'version':'=0.1.0','default-features':False} and cargo['patch']['crates-io'][name]=={'path':'patches/'+name},'Wave81 exact local mapping')
  orig=tomllib.loads((v/'Cargo.toml').read_text()); patched=tomllib.loads((p/'Cargo.toml').read_text())
  must(orig['package']['rust-version']=='1.89' and patched['package']['rust-version']=='1.85' and orig['package']['license']==patched['package']['license']=='MIT','Wave81 version/license')
  must([f['path'] for f in r['changed_files']]==paths,'Wave81 strict paths')
  a={x.relative_to(v).as_posix() for x in v.rglob('*') if x.is_file()}-{'.cargo-checksum.json'}
  z={x.relative_to(p).as_posix() for x in p.rglob('*') if x.is_file()}
  must(a==z and len(a)==row['verified_vendor_files'],'Wave81 pristine member inventory')
  for x in a-set(paths):must(h(v/x)==h(p/x),'Wave81 unexpected change '+x)
  exact=''
  for f in r['changed_files']:
   x=f['path'];must(h(v/x)==f['pristine_sha256'] and h(p/x)==f['sha256'],'Wave81 file hashes '+x)
   exact+=diff((v/x).read_text(),(p/x).read_text(),x)
  pd=root/'patches'/(name+'.strict.diff')
  must(pd.read_text()==exact and h(pd)==r['strict_diff_sha256'],'Wave81 exact pristine patch')
 return prior
