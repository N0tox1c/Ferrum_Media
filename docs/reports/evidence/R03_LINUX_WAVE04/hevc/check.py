from pathlib import Path
import hashlib,sys,subprocess,re,json
d=Path(__file__).parent.resolve();r=d.parent/'reference-rebuilt'
sha=lambda p: hashlib.sha256(Path(p).read_bytes()).hexdigest()
def run(cmd,inp=None):
 p=subprocess.run(cmd,input=inp,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=False);assert p.returncode==0,(cmd,p.stderr.decode(errors='replace'));return p.stdout
def raw(h):
 return b''.join(bytes.fromhex(l.partition(':')[2].strip().partition('  ')[0]) for l in h.splitlines() if l)
def split(h):
 c=re.split(b'\x00\x00\x00?\x01',h);assert not c[0] and all(c[1:]);return c[1:]
def decode(p):
 z=run([r/'ffmpeg','-v','error','-xerror','-i',p,'-c:v','rawvideo','-pix_fmt','yuv420p','-f','rawvideo','pipe:1']);return len(z), hashlib.sha256(z).hexdigest()
q=json.loads((d/'fixture.json').read_text()); hvcc=raw(q['streams'][0]['extradata']); samples=[raw(qi['data']) for qi in q['packets']]
fixture=Path(sys.argv[1]) if len(sys.argv)>1 else d/'target/release/fm-codec-fixture'
out=bytearray()
for n in samples: out+=run([fixture,'hevc-bsf'],len(hvcc).to_bytes(4,'big')+hvcc+n)
(d/'own.h265').write_bytes(out)
reference=split((d/'ref.h265').read_bytes()); actual=split(out);assert reference==actual
decoded_src=decode(d/'input.mp4'); decoded_ref=decode(d/'ref.h265'); decoded_out=decode(d/'own.h265');assert decoded_src==decoded_ref==decoded_out
print(json.dumps(dict(profile=q['streams'][0]['profile'],configuration_bytes=len(hvcc),sample_bytes=list(map(len,samples)),NAL_types=[(x[0]>>1)&63 for x in actual],NAL_lengths=list(map(len,actual)),normalized_identical=len(actual),pixel_bytes=decoded_src[0],pixel_sha256=decoded_src[1],reference_sha256=sha(r/'ffmpeg'),candidate_sha256=sha(fixture),fixture_sha256=sha(d/'input.mp4'),source='4 frames, IDR + CRA, Main x265 fixture; pinned FFmpeg 9.1 oracle.'),indent=2))
