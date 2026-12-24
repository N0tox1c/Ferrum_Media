from pathlib import Path
import subprocess as s,hashlib,json
r=Path(__file__).resolve().parent;c=r/'target/debug/rffmpeg';d=r/'negative';d.mkdir(exist_ok=True)
src=r/'fixtures/bframes-aac.mp4';raw=src.read_bytes();sha=lambda p:hashlib.sha256(p.read_bytes()).hexdigest()
def patch_box(tag,index,rep):
 # fixtures use ordinary 32-bit box lengths and unique stbl occurrences; mutate test-only copies
 p=raw.find(tag); assert p>=4 and int.from_bytes(raw[p-4:p],'big')>8
 return raw[:p+index]+rep+raw[p+index+len(rep):]
cases={
 'bad-top-size': (2).to_bytes(4,'big')+raw[4:],
 'truncated':raw[:-12],
 'chunk-out-of-mdat':patch_box(b'stco',12,(4).to_bytes(4,'big')),
 'invalid-sync-index':patch_box(b'stss',12,(2).to_bytes(4,'big')),
 'invalid-roll-distance':patch_box(b'sgpd',20,b'\xff\xfe'),
 'invalid-sample-count':patch_box(b'stsz',12,(0xffffffff).to_bytes(4,'big')),
 'inband-parameter-entry':raw.replace(b'avc1',b'avc3'), # allow only if explicitly validated
}
# Fragmented file produced from synthetic source; file is standalone test copy.
frag=d/'fragmented.mp4';s.run(['/usr/bin/ffmpeg','-v','error','-y','-i',str(src),'-c','copy','-movflags','+frag_keyframe+empty_moov',str(frag)],check=True)
paths={}
for k,b in cases.items():p=d/(k+'.mp4');p.write_bytes(b);paths[k]=p
paths['fragmented']=frag
results=[]
def run(label,p,out,flags=True,start=2400,dur=1200):
 if out.exists() or out.is_symlink():before=sha(out)
 else:before=None
 h=sha(p)
 x=s.run([str(c),'clip','-i',str(p),'--start-ms',str(start),'--duration-ms',str(dur),*(['--allow-metadata-loss'] if flags else []),str(out)],capture_output=True,timeout=60)
 ok=(sha(p)==h and ((not out.exists() and not out.is_symlink()) if before is None else sha(out)==before))
 results.append(dict(label=label,rc=x.returncode,preserved=ok,stderr=x.stderr.decode(errors='replace')))
for k,p in paths.items():run(k,p,d/(k+'.out.mp4'))
run('no-consent',src,d/'no-consent.mp4',False)
run('out-of-range',src,d/'out-of-range.mp4',True,5900,1000)
run('source-as-output',src,src)
alias=d/'input-alias.mp4'
if not alias.exists():alias.hardlink_to(src)
run('source-hardlink',src,alias)
assert not any(x.name.startswith('.fm-') for x in d.iterdir())
print(json.dumps(results,indent=2))
