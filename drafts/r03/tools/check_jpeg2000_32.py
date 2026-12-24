"""Bounded bare JPEG2000 reversible RGB24 two-way FFmpeg 9.1 oracle."""
import argparse,hashlib,json,subprocess,tempfile
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
a=p.parse_args()
for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert hashlib.sha256(Path(v).read_bytes()).hexdigest()==h
def run(cmd,data=None):return subprocess.check_output(cmd,input=data)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
results=[];rejected=[]
with tempfile.TemporaryDirectory() as td:
 for w,h in [(16,16),(33,21),(64,48),(127,65)]:
  raw=bytes((x*73+y*41+c*37)%256 for y in range(h) for x in range(w) for c in range(3));enc=[a.candidate,'video-encode','jpeg2000','rgb24',str(w),str(h)];dec=[a.candidate,'video-decode','jpeg2000','rgb24',str(w),str(h)];ours=run(enc,raw);f=Path(td)/'ours.j2k';f.write_bytes(ours);info=json.loads(run([a.ffprobe,'-v','error','-show_streams','-of','json',str(f)]))['streams'][0];assert info['codec_name']=='jpeg2000' and (info['width'],info['height'])==(w,h) and info['pix_fmt']=='rgb24';assert run([a.ffmpeg,'-v','error','-i',str(f),'-pix_fmt','rgb24','-f','rawvideo','-'])==raw
  ff=[a.ffmpeg,'-v','error','-f','rawvideo','-pix_fmt','rgb24','-s',f'{w}x{h}','-i','-','-frames:v','1','-c:v','jpeg2000'];ref=run(ff+['-format','j2k','-pred','1','-f','image2pipe','-'],raw);assert run(dec,ref)==raw
  results.append(dict(width=w,height=h,raw_sha256=hashlib.sha256(raw).hexdigest(),native_bytes=len(ours),reference_bytes=len(ref),native_sha256=hashlib.sha256(ours).hexdigest(),ref_sha256=hashlib.sha256(ref).hexdigest()))
  if w==64:
   for why,wire,cmd in [('truncate',ref[:-1],dec),('trailing',ref+b'\xff\xd9',dec),('geometry',ref,[a.candidate,'video-decode','jpeg2000','rgb24','63',str(h)]),('lossy',run(ff+['-format','j2k','-pred','0','-f','image2pipe','-'],raw),dec),('multi-tile',run(ff+['-format','j2k','-pred','1','-tile_width','32','-f','image2pipe','-'],raw),dec),('jp2',run(ff+['-format','jp2','-pred','1','-f','image2pipe','-'],raw),dec),('short-rgb',raw[:-1],enc)]:
    p=subprocess.run(cmd,input=wire,capture_output=True);assert p.returncode and not p.stdout,(why,p.returncode);rejected.append(why)
print(json.dumps(dict(profile='RGB24 bare reversible J2K, no MCT single tile',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=results,rejected=rejected)))
