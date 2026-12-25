"""Wave74: exact replay archived Wave64 patch against pristine sources."""
import difflib,json,re,shutil,tempfile
from hashlib import sha256
from pathlib import Path
def replay_verify_wave74(root,base,packages,predecessor_lock_sha256):
 def must(ok,msg):
  if not ok: raise SystemExit(msg)
 def h(p):return sha256(p.read_bytes()).hexdigest()
 old=json.loads((base/'wave64-dolby-patch.json').read_text());new=json.loads((base/'wave74-dolby-patch.json').read_text())
 must(new['prior_lock_sha256']==new['lock_sha256']==predecessor_lock_sha256,'Wave74 unchanged lock')
 must(all(old[k]==new[k] for k in ('name','version','archive_sha256','vendor_manifest_sha256')),'Wave74 Dolby identity')
 d0=base/'wave64-oxideav-ac3.strict.diff';d1=root/'patches'/'oxideav-ac3.strict.diff'
 must(h(d0)==old['strict_diff_sha256']==new['prior_strict_diff_sha256'],'Wave74 immutable Wave64 receipt')
 v=root/'vendor'/'oxideav-ac3-0.0.11';p=root/'patches'/'oxideav-ac3'
 paths=[f['path'] for f in old['changed_files']]
 must(paths==[f['path'] for f in new['changed_files']]==['src/encoder.rs','src/eac3/encoder.rs'],'Wave74 Dolby paths')
 t=tempfile.TemporaryDirectory();prior=Path(t.name);shutil.copytree(v/'src',prior/'src')
 lines=d0.read_text().splitlines(keepends=True);i=0;seen=[]
 while i<len(lines):
  must(lines[i].startswith('--- a/'),'Wave64 exact header');path=lines[i][6:].rstrip('\n');i+=1
  must(path in paths and path not in seen and lines[i]=='+++ b/'+path+'\n','Wave64 path');seen.append(path);i+=1
  orig=(v/path).read_text().splitlines(keepends=True);out=[];pos=0
  while i<len(lines) and not lines[i].startswith('--- a/'):
   line=lines[i];i+=1
   if line.startswith('@@'):
    m=re.match(r'^@@ -(\d+)(?:,\d+)? \+\d+(?:,\d+)? @@',line);must(m is not None,'Wave64 exact hunk')
    start=int(m.group(1))-1;must(start>=pos,'Wave64 hunk order');out.extend(orig[pos:start]);pos=start
   elif line[0] in (' ','-'):
    must(pos<len(orig) and orig[pos]==line[1:],'Wave64 exact context')
    if line[0]==' ':out.append(line[1:])
    pos+=1
   elif line[0]=='+':out.append(line[1:])
   else:must(False,'Wave64 unexpected line')
  out.extend(orig[pos:]);(prior/path).write_text(''.join(out))
 must(seen==paths,'Wave64 replayed paths')
 exact=[]
 for f,pr in zip(new['changed_files'],old['changed_files']):
  path=f['path'];must(path==pr['path'] and f['prior_sha256']==pr['sha256']==h(prior/path) and f['pristine_sha256']==pr['pristine_sha256']==h(v/path) and f['sha256']==h(p/path),'Wave74 file chain')
  exact.extend(difflib.unified_diff((v/path).read_text().splitlines(keepends=True),(p/path).read_text().splitlines(keepends=True),fromfile='a/'+path,tofile='b/'+path))
 must(d1.read_bytes()==''.join(exact).encode() and h(d1)==new['strict_diff_sha256'],'Wave74 exact pristine diff')
 a={x.relative_to(v).as_posix() for x in (v/'src').rglob('*') if x.is_file()};b={x.relative_to(p).as_posix() for x in (p/'src').rglob('*') if x.is_file()}
 must(a==b,'Wave74 Dolby pristine inventory')
 for f in a-set(paths):must(h(v/f)==h(p/f),'Wave74 unexpected Dolby source change '+f)
 return t
