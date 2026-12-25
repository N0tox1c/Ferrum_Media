"""Wave71 encoder: exact replay archived Wave70 pristine patch and Wave10."""
from hashlib import sha256
import difflib,json,re,shutil,tempfile
from pathlib import Path
from verify_wave70_aacenc_patch import verify_wave70_aacenc
def verify_wave71_aacenc(root,base,packages,predecessor_lock_sha256):
 def must(ok,msg):
  if not ok: raise SystemExit(msg)
 def h(p):return sha256(p.read_bytes()).hexdigest()
 old=json.loads((base/'wave70-aacenc-patch.json').read_text());new=json.loads((base/'wave71-aacenc-patch.json').read_text())
 must(new['prior_lock_sha256']==predecessor_lock_sha256 and new['lock_delta'] is None,'Wave71 AAC encoder unchanged lock')
 must(all(old[k]==new[k] for k in ('name','version','archive_sha256','vendor_manifest_sha256')),'Wave71 AAC encoder provenance')
 d0=base/'wave70-rust-motion-aacenc.strict.diff';d1=root/'patches'/'rust-motion-aacenc.strict.diff'
 must(h(d0)==old['strict_diff_sha256']==new['prior_strict_diff_sha256'],'Wave71 immutable prior receipt')
 v=root/'vendor'/'rust-motion-aacenc-1.3.0';p=root/'patches'/'rust-motion-aacenc';path='src/lib.rs'
 f=new['changed_files'][0];pr=old['changed_files'][0]
 must(len(new['changed_files'])==1 and f['path']==pr['path']==path and f['pristine_sha256']==pr['pristine_sha256'] and f['prior_sha256']==pr['sha256'],'Wave71 AAC encoder chain')
 orig=(v/path).read_text().splitlines(keepends=True);lines=d0.read_text().splitlines(keepends=True)
 must(lines[:2]==['--- upstream/'+path+'\n','+++ patched/'+path+'\n'],'Wave70 predecessor header')
 out=[];pos=0
 for line in lines[2:]:
  if line.startswith('@@'):
   m=re.match(r'^@@ -(\d+)(?:,\d+)? \+\d+(?:,\d+)? @@',line);must(m is not None,'Wave70 hunk')
   start=int(m.group(1))-1;must(start>=pos,'Wave70 exact hunk order');out.extend(orig[pos:start]);pos=start
  elif line[0] in (' ','-'):
   must(pos<len(orig) and orig[pos]==line[1:],'Wave70 exact context')
   if line[0]==' ':out.append(line[1:])
   pos+=1
  elif line[0]=='+':out.append(line[1:])
  else:must(False,'Wave70 unexpected line')
 out.extend(orig[pos:])
 with tempfile.TemporaryDirectory() as td:
  prev=Path(td);shutil.copytree(v/'src',prev/'src');(prev/path).write_text(''.join(out))
  must(h(prev/path)==f['prior_sha256'],'Wave70 replayed source digest')
  verify_wave70_aacenc(root,base,packages,predecessor_lock_sha256,prev,d0)
 current=(p/path).read_text().splitlines(keepends=True)
 exact=''.join(difflib.unified_diff(orig,current,fromfile='upstream/'+path,tofile='patched/'+path)).encode()
 must(h(v/path)==f['pristine_sha256'] and h(p/path)==f['sha256'] and exact==d1.read_bytes() and h(d1)==new['strict_diff_sha256'],'Wave71 exact current diff')
 a={x.relative_to(v).as_posix() for x in (v/'src').rglob('*') if x.is_file()};b={x.relative_to(p).as_posix() for x in (p/'src').rglob('*') if x.is_file()}
 must(a==b,'Wave71 AAC encoder source inventory')
 for f in a-{path}:must(h(v/f)==h(p/f),'Wave71 AAC encoder unexpected changed file '+f)
