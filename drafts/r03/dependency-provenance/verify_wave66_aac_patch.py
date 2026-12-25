"""Wave66 AAC strict patch chain: replay immutable Wave65 then verify current."""
from hashlib import sha256
import difflib,json,re,shutil,tempfile
from pathlib import Path
from verify_wave65_aac_patch import verify_wave65_aac
def verify_wave66_aac(root,base,packages,wave64_lock_sha256,wave65_lock_sha256,patched_override=None,diff_override=None):
    def must(ok,msg):
        if not ok: raise SystemExit(msg)
    def h(p):return sha256(p.read_bytes()).hexdigest()
    a65=json.loads((base/'wave65-aac-patch.json').read_text())
    a66=json.loads((base/'wave66-aac-patch.json').read_text())
    must(a66['prior_lock_sha256']==wave65_lock_sha256 and a66['lock_delta'] is None,'Wave66 AAC unchanged dependency edge')
    must(all(a65[k]==a66[k] for k in ('name','version','archive_sha256','vendor_manifest_sha256')),'Wave66 AAC previous package identity')
    old=base/'wave65-aac.strict.diff'
    must(h(old)==a65['strict_diff_sha256']==a66['prior_strict_diff_sha256'],'Wave66 AAC immutable predecessor diff')
    vendor=root/'vendor'/'symphonia-codec-aac-0.5.5';patched=patched_override or root/'patches'/'symphonia-codec-aac'
    paths=['src/aac/cpe.rs','src/aac/mod.rs','src/common.rs']
    must([f['path'] for f in a66['changed_files']]==paths,'Wave66 AAC changed paths')
    # Replay every archived Wave65 file hunk exactly, no offset/fuzz, then use
    # the original Wave65 verifier (including its prior receipt) on that tree.
    with tempfile.TemporaryDirectory() as t:
        replay_root=Path(t);shutil.copytree(vendor/'src',replay_root/'src')
        lines=old.read_text().splitlines(keepends=True);i=0;seen=[]
        while i<len(lines):
            must(lines[i].startswith('--- a/'),'Wave65 AAC replay path')
            path=lines[i][6:].rstrip('\n');i+=1
            must(path in paths and path not in seen and lines[i]=='+++ b/'+path+'\n','Wave65 AAC replay path pair')
            seen.append(path);i+=1;pos=0;out=[]
            original=(vendor/path).read_text().splitlines(keepends=True)
            while i<len(lines) and not lines[i].startswith('--- a/'):
                line=lines[i];i+=1
                if line.startswith('@@'):
                    match=re.match(r'^@@ -(\d+)(?:,\d+)? \+\d+(?:,\d+)? @@',line)
                    must(match is not None,'Wave65 AAC replay hunk')
                    start=int(match.group(1))-1;must(start>=pos,'Wave65 AAC replay hunk order')
                    out.extend(original[pos:start]);pos=start
                elif line.startswith((' ','-')):
                    must(pos<len(original) and original[pos]==line[1:],'Wave65 AAC replay context')
                    if line[0]==' ':out.append(line[1:])
                    pos+=1
                elif line.startswith('+'):out.append(line[1:])
                else:must(False,'Wave65 AAC replay unexpected line')
            out.extend(original[pos:]);(replay_root/path).write_text(''.join(out))
        must(seen==paths,'Wave65 AAC replay file count')
        verify_wave65_aac(root,base,packages,wave64_lock_sha256,replay_root,old)
    exact=[]
    for f,prior in zip(a66['changed_files'],a65['changed_files']):
        path=f['path']
        must(path==prior['path'] and f['prior_sha256']==prior['sha256'] and f['pristine_sha256']==prior['pristine_sha256'],'Wave66 AAC predecessor source receipt')
        must(h(vendor/path)==f['pristine_sha256'] and h(patched/path)==f['sha256'],'Wave66 AAC current source receipt')
        exact.extend(difflib.unified_diff((vendor/path).read_text().splitlines(keepends=True),(patched/path).read_text().splitlines(keepends=True),fromfile="a/"+path,tofile="b/"+path))
    d=diff_override or root/'patches'/'symphonia-codec-aac.strict.diff'
    must(d.read_bytes()==''.join(exact).encode() and h(d)==a66['strict_diff_sha256'],'Wave66 AAC exact current diff')
    orig={f.relative_to(vendor).as_posix() for f in (vendor/'src').rglob('*') if f.is_file()}
    live={f.relative_to(patched).as_posix() for f in (patched/'src').rglob('*') if f.is_file()}
    must(orig==live,'Wave66 AAC pristine inventory')
    for path in orig-set(paths):must(h(vendor/path)==h(patched/path),'Wave66 AAC unexpected source change '+path)
