"""Wave65 strict AAC patch receipts, independently callable by verify.py."""
from hashlib import sha256
import difflib
import json
import re
from pathlib import Path

def verify_wave65_aac(root, base, packages, prior_lock_sha256, patch_root=None, diff_path=None):
    def must(ok,msg):
        if not ok: raise SystemExit(msg)
    def h(p):return sha256(p.read_bytes()).hexdigest()
    aac=json.loads((base/'wave65-aac-patch.json').read_text())
    must(aac['prior_lock_sha256']==prior_lock_sha256 and aac['lock_delta'] is None,'Wave65 AAC prior lock/no edge delta')
    must((aac['name'],aac['version'])==('symphonia-codec-aac','0.5.5'),'Wave65 AAC identity')
    row=next(r for r in packages if (r['name'],r['version'])==('symphonia-codec-aac','0.5.5'))
    must(not row['locked_registry'] and (row['registry_archive_sha256'],row['vendor_manifest_sha256'])==(aac['archive_sha256'],aac['vendor_manifest_sha256']),'Wave65 AAC pristine admission')
    vendor=root/'vendor'/'symphonia-codec-aac-0.5.5';patched=patch_root or root/'patches'/'symphonia-codec-aac'
    changed=aac['changed_files'];paths=['src/aac/cpe.rs','src/aac/mod.rs','src/common.rs']
    must([f['path'] for f in changed]==paths,'Wave65 AAC changed paths')
    old=base/'pre-wave65-aac.strict.diff'
    must(h(old)==aac['prior_strict_diff_sha256'],'Wave65 AAC previous exact diff')
    original=(vendor/'src/aac/mod.rs').read_text().splitlines(keepends=True);lines=old.read_text().splitlines(keepends=True)
    must(lines[:2]==['--- a/src/aac/mod.rs\n','+++ b/src/aac/mod.rs\n'],'Wave65 AAC predecessor file')
    pos=0;replay=[]
    for line in lines[2:]:
        if line.startswith('@@'):
            match=re.match(r'^@@ -(\d+)(?:,\d+)? \+\d+(?:,\d+)? @@',line)
            must(match is not None,'Wave65 AAC predecessor hunk')
            start=int(match.group(1))-1
            must(start>=pos,'Wave65 AAC predecessor hunk order')
            replay.extend(original[pos:start]);pos=start
        elif line.startswith((' ','-')):
            must(pos<len(original) and original[pos]==line[1:],'Wave65 AAC predecessor context')
            if line[0]==' ':replay.append(line[1:])
            pos+=1
        elif line.startswith('+'):replay.append(line[1:])
        else:must(False,'Wave65 AAC unexpected prior diff line')
    replay.extend(original[pos:])
    must(sha256(''.join(replay).encode()).hexdigest()==changed[1]['prior_sha256'] and all(changed[i]['prior_sha256']==changed[i]['pristine_sha256'] for i in (0,2)),'Wave65 AAC predecessor source receipt')
    exact=[]
    for f in changed:
        path=f['path'];must(h(vendor/path)==f['pristine_sha256'] and h(patched/path)==f['sha256'],'Wave65 AAC changed file receipt')
        exact.extend(difflib.unified_diff((vendor/path).read_text().splitlines(keepends=True),(patched/path).read_text().splitlines(keepends=True),fromfile='a/'+path,tofile='b/'+path))
    d=diff_path or root/'patches'/'symphonia-codec-aac.strict.diff'
    must(d.read_bytes()==''.join(exact).encode() and h(d)==aac['strict_diff_sha256'],'Wave65 AAC exact pristine diff')
    orig={f.relative_to(vendor).as_posix() for f in (vendor/'src').rglob('*') if f.is_file()}
    live={f.relative_to(patched).as_posix() for f in (patched/'src').rglob('*') if f.is_file()}
    must(orig==live,'Wave65 AAC pristine file inventory')
    for path in orig-set(paths):must(h(vendor/path)==h(patched/path),'Wave65 AAC unexpected source change '+path)
