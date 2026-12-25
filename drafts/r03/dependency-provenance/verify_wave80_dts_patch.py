"""Wave80: replay immutable Wave79 patch exactly, then verify current DTS patch."""
from hashlib import sha256
from pathlib import Path
import difflib,json,re,shutil,tempfile
from verify_wave79_dts_patch import verify_wave79_dts

def verify_wave80_dts(root,base,packages,lock_text=None):
 def must(ok,msg):
  if not ok: raise SystemExit(msg)
 def h(p):return sha256(p.read_bytes()).hexdigest()
 old=json.loads((base/'wave79-dts-patch.json').read_text());new=json.loads((base/'wave80-dts-patch.json').read_text())
 must(all(old[k]==new[k] for k in ('name','version','archive_sha256','vendor_manifest_sha256')),'Wave80 identity')
 must(new['prior_lock_sha256']==new['lock_sha256']==old['lock_sha256']==sha256((lock_text if lock_text is not None else (root/'Cargo.lock').read_text()).encode()).hexdigest(),'Wave80 unchanged lock')
 d0=base/'wave79-oxideav-dts.strict.diff';d1=root/'patches'/'oxideav-dts.strict.diff';v=root/'vendor'/'oxideav-dts-0.0.2';p=root/'patches'/'oxideav-dts'
 must(h(d0)==old['strict_diff_sha256']==new['prior_strict_diff_sha256'],'Wave80 immutable Wave79 receipt')
 paths=['src/encoder.rs','src/lfe_analysis.rs'];must([f['path'] for f in old['changed_files']]==[f['path'] for f in new['changed_files']]==paths,'Wave80 DTS paths')
 with tempfile.TemporaryDirectory() as td:
  prior=Path(td);shutil.copytree(v/'src',prior/'src')
  for x in ('Cargo.toml','LICENSE','README.md'):shutil.copy2(v/x,prior/x)
  lines=d0.read_text().splitlines(True);i=0;seen=[]
  while i<len(lines):
   must(lines[i].startswith('--- a/'),'Wave79 exact header');path=lines[i][6:].rstrip('\n');i+=1
   must(path in paths and path not in seen and lines[i]=='+++ b/'+path+'\n','Wave79 path');seen.append(path);i+=1
   orig=(v/path).read_text().splitlines(True);out=[];pos=0
   while i<len(lines) and not lines[i].startswith('--- a/'):
    line=lines[i];i+=1
    if line.startswith('@@'):
     m=re.match(r'^@@ -(\d+)(?:,\d+)? \+\d+(?:,\d+)? @@',line);must(m is not None,'Wave79 hunk');start=int(m.group(1))-1;must(start>=pos,'Wave79 hunk order');out.extend(orig[pos:start]);pos=start
    elif line.startswith((' ','-')):
     must(pos<len(orig) and orig[pos]==line[1:],'Wave79 exact context')
     if line[0]==' ':out.append(line[1:])
     pos+=1
    elif line.startswith('+'):out.append(line[1:])
    else:must(False,'Wave79 unexpected line')
   out.extend(orig[pos:]);(prior/path).write_text(''.join(out))
  must(seen==paths,'Wave79 replay paths');prior_lock=verify_wave79_dts(root,base,packages,prior,d0,lock_text)
 exact=[]
 for f,pr in zip(new['changed_files'],old['changed_files']):
  x=f['path'];must(x==pr['path'] and f['prior_sha256']==pr['sha256'] and f['pristine_sha256']==pr['pristine_sha256']==h(v/x) and f['sha256']==h(p/x),'Wave80 source chain '+x)
  exact.extend(difflib.unified_diff((v/x).read_text().splitlines(True),(p/x).read_text().splitlines(True),fromfile='a/'+x,tofile='b/'+x))
 must(d1.read_bytes()==''.join(exact).encode() and h(d1)==new['strict_diff_sha256'],'Wave80 exact pristine diff')
 a={x.relative_to(v).as_posix() for x in (v/'src').rglob('*') if x.is_file()};b={x.relative_to(p).as_posix() for x in (p/'src').rglob('*') if x.is_file()};must(a==b,'Wave80 source inventory')
 for x in (a-set(paths))|{'Cargo.toml','LICENSE','README.md'}:must(h(v/x)==h(p/x),'Wave80 unexpected change '+x)
 return prior_lock
