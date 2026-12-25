"""Wave79: prove exact DTS path admission and return immutable predecessor lock."""
from hashlib import sha256
import difflib,json,tomllib

def verify_wave79_dts(root,base,packages,patched_override=None,diff_override=None,lock_text=None):
 def must(ok,msg):
  if not ok: raise SystemExit(msg)
 def h(p):return sha256(p.read_bytes()).hexdigest()
 def sh(s):return sha256(s.encode()).hexdigest()
 r=json.loads((base/'wave79-dts-patch.json').read_text())
 must((r['name'],r['version'],r['package_path'])==('oxideav-dts','0.0.2','patches/oxideav-dts'),'Wave79 package identity')
 row=next(x for x in packages if (x['name'],x['version'])==(r['name'],r['version']))
 v=root/'vendor'/'oxideav-dts-0.0.2';p=patched_override or root/r['package_path']
 must(not row['locked_registry'] and row['registry_archive_sha256']==r['archive_sha256'] and row['vendor_manifest_sha256']==r['vendor_manifest_sha256']==h(v/'.cargo-checksum.json'),'Wave79 DTS pristine provenance')
 must(tomllib.loads((root/'Cargo.toml').read_text())['patch']['crates-io'][r['name']]=={'path':r['package_path']},'Wave79 mapping')
 text=lock_text if lock_text is not None else (root/'Cargo.lock').read_text();local='name = "oxideav-dts"\nversion = "0.0.2"\n';fields=r['removed_lock_fields']
 must(fields=={'source':'registry+https://github.com/rust-lang/crates.io-index','checksum':r['archive_sha256']} and sh(text)==r['lock_sha256'] and text.count(local)==1,'Wave79 lock fields')
 prior=text.replace(local,local+f'source = "{fields["source"]}"\nchecksum = "{fields["checksum"]}"\n',1)
 must(sh(prior)==r['prior_lock_sha256']=='87e2be3ddcef371a6021423396cd5d9d651749b11c96a71fea7473086681cd92','Wave79 exact reverse lock delta')
 paths=['src/encoder.rs','src/lfe_analysis.rs'];must([f['path'] for f in r['changed_files']]==paths,'Wave79 DTS changed paths')
 exact=[]
 for f in r['changed_files']:
  x=f['path'];must(h(v/x)==f['pristine_sha256'] and h(p/x)==f['sha256'],'Wave79 file receipt '+x)
  exact.extend(difflib.unified_diff((v/x).read_text().splitlines(True),(p/x).read_text().splitlines(True),fromfile='a/'+x,tofile='b/'+x))
 d=diff_override or root/'patches'/'oxideav-dts.strict.diff';must(d.read_bytes()==''.join(exact).encode() and h(d)==r['strict_diff_sha256']=='05ae1839714f6f18f03882b18a8d603e691a1223bf26659654b4f21c7c0f579b','Wave79 exact experiment replay')
 a={x.relative_to(v).as_posix() for x in (v/'src').rglob('*') if x.is_file()};b={x.relative_to(p).as_posix() for x in (p/'src').rglob('*') if x.is_file()}
 must(a==b,'Wave79 pristine source inventory')
 for x in (a-set(paths))|{'Cargo.toml','LICENSE','README.md'}:must(h(v/x)==h(p/x),'Wave79 unexpected source/metadata change '+x)
 return prior
