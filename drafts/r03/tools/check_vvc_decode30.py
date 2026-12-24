"""Cross-decoder VVC canonical IDR qualification, native-generated fixtures only."""
import argparse,hashlib,json,random,subprocess,struct
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):
 assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,data):return subprocess.check_output(cmd,input=data,stderr=subprocess.PIPE,timeout=60)
cases=[];rejected=[]
for k in ('flat','ramp','noise'):
 rng=random.Random(42);n=64*64
 samples=[513 if k=='flat' else 64+(i*13+i//64*7)%876 if k=='ramp' else rng.randrange(64,941) for i in range(n*3//2)]
 raw=struct.pack('<%dH'%len(samples),*samples)
 blob=run([a.candidate,'video-encode','vvc','yuv420p10le','64','64'],raw)
 f=json.loads(run([a.ffprobe,'-v','error','-f','vvc','-show_frames','-show_streams','-of','json','pipe:0'],blob))
 frame,=f['frames'];stream,=f['streams']
 assert (frame['width'],frame['height'],frame['pix_fmt'],frame['pict_type'],frame['key_frame'])==(64,64,'yuv420p10le','I',1)
 assert stream['codec_name']=='vvc'
 ref=run([a.ffmpeg,'-v','error','-xerror','-f','vvc','-i','pipe:0','-f','rawvideo','-pix_fmt','yuv420p10le','pipe:1'],blob)
 native=run([a.candidate,'video-decode','vvc','yuv420p10le','64','64'],blob)
 assert len(ref)==len(raw)==len(native) and ref==native
 cases.append(dict(pattern=k,profile=stream['profile'],bytes=len(native),packet_sha=sha(blob),decoded_sha=sha(native)))
wrong=bytearray(blob);wrong[6]^=1
for name,w,h,fmt,data in [
 ('bad_sps',64,64,'yuv420p10le',bytes(wrong)),('truncated',64,64,'yuv420p10le',blob[:67]),
 ('merged',64,64,'yuv420p10le',blob+blob),('oversize',64,64,'yuv420p10le',blob+bytes(16385)),
 ('wrong_geometry',128,64,'yuv420p10le',blob),('wrong_precision',64,64,'yuv420p',blob),
 ('leading_junk',64,64,'yuv420p10le',b'x'+blob)]:
 q=subprocess.run([a.candidate,'video-decode','vvc',fmt,str(w),str(h)],input=data,capture_output=True,timeout=60)
 assert q.returncode and not q.stdout,name;rejected.append(name)
print(json.dumps(dict(passed=len(cases),cases=cases,rejected=rejected,decoded_bytes=sum(c['bytes'] for c in cases),fixture_origin='native Wave29 encoder; no independent external VVC encoder available',candidate_sha=a.candidate_sha,reference_sha=a.ffmpeg_sha,probe_sha=a.ffprobe_sha),indent=2))
