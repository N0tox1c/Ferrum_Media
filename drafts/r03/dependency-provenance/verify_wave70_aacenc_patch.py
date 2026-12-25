"""Wave70 encoder: independently replay immutable Wave10 pristine diff."""
from pathlib import Path
from hashlib import sha256
import difflib,json
def verify_wave70_aacenc(root,base,packages,predecessor_lock_sha256,patched_override=None,diff_override=None):
 def must(ok,msg):
  if not ok: raise SystemExit(msg)
 def h(p):return sha256(p.read_bytes()).hexdigest()
 def sh(t):return sha256(t.encode()).hexdigest()
 r=json.loads((base/'wave70-aacenc-patch.json').read_text())
 v=root/'vendor'/'rust-motion-aacenc-1.3.0';p=patched_override or root/'patches'/'rust-motion-aacenc'
 must(r['name']=='rust-motion-aacenc' and r['version']=='1.3.0' and r['lock_delta'] is None and r['prior_lock_sha256']==predecessor_lock_sha256,'Wave70 AAC encoder unchanged lock')
 pkg=next(x for x in packages if x['name']==r['name'] and x['version']==r['version'])
 must(pkg['registry_archive_sha256']==r['archive_sha256'] and pkg['vendor_manifest_sha256']==r['vendor_manifest_sha256']==h(v/'.cargo-checksum.json'),'Wave70 AAC encoder origin')
 old=base/'wave10-rust-motion-aacenc.strict.diff';d=diff_override or root/'patches'/'rust-motion-aacenc.strict.diff'
 must(h(old)==r['prior_strict_diff_sha256']=='18493c68c02d266b5bfb4b26c912eb2df2d87793ca14dd1f4a2815399c04aa05','Wave10 immutable AAC encoder diff')
 must(len(r['changed_files'])==1 and r['changed_files'][0]['path']=='src/lib.rs','Wave70 AAC encoder changed path')
 f=r['changed_files'][0];path=f['path'];orig=(v/path).read_text();cur=(p/path).read_text()
 prior=orig.replace('if !samples.len().is_multiple_of(self.channels) {','if self.channels == 0 || samples.len() % self.channels != 0 {')
 def exact(a,b):return ''.join(difflib.unified_diff(a.splitlines(keepends=True),b.splitlines(keepends=True),fromfile='upstream/'+path,tofile='patched/'+path)).encode()
 must(exact(orig,prior)==old.read_bytes() and sh(prior)==f['prior_sha256'],'Wave10 exact pristine replay')
 must(h(v/path)==f['pristine_sha256'] and h(p/path)==f['sha256'] and exact(orig,cur)==d.read_bytes() and h(d)==r['strict_diff_sha256'],'Wave70 AAC encoder exact diff')
 a={x.relative_to(v).as_posix() for x in (v/'src').rglob('*') if x.is_file()};b={x.relative_to(p).as_posix() for x in (p/'src').rglob('*') if x.is_file()}
 must(a==b,'Wave70 AAC encoder source inventory')
 for f in a-{path}:must(h(v/f)==h(p/f),'Wave70 AAC encoder unexpected changed file '+f)
