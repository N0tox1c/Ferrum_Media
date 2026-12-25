"""FFmpeg 9.1 VC-2 HQ 12-bit D/E, exact native q0 and exact foreign-decoder comparisons."""
import argparse
import hashlib
import json
from pathlib import Path
import random
import struct
import subprocess

parser = argparse.ArgumentParser()
for name in ('candidate', 'ffmpeg', 'ffprobe', 'candidate-sha', 'ffmpeg-sha', 'ffprobe-sha'):
    parser.add_argument('--' + name, required=True)
a = parser.parse_args()
def sha(blob):
    return hashlib.sha256(blob).hexdigest()
def run(cmd, data=None, reject=False):
    p = subprocess.run(cmd, input=data, capture_output=True, timeout=90)
    if reject:
        assert p.returncode != 0 and not p.stdout, (cmd, p.stdout[:32])
    else:
        assert p.returncode == 0, (cmd, p.stderr[:500])
    return p.stdout

for path, digest in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:
    assert sha(Path(path).read_bytes()) == digest
for path, name in [(a.ffmpeg, 'ffmpeg'), (a.ffprobe, 'ffprobe')]:
    assert run([path,'-version']).startswith((name + ' version 9.1 ').encode())

cases = []
rejects = 0
for pix in ['yuv420p12le','yuv444p12le']:
    for w,h in [(32,24),(66,50),(128,96)]:
        n = w*h*3 if '444' in pix else w*h*3//2
        randoms = random.Random(3637 + w + h)
        for pattern in ['edges','noise','ramp']:
            vals = ([0,1,2,3,4092,4093,4094,4095]*(n//8+1))[:n] if pattern == 'edges' else (
                [randoms.randrange(4096) for _ in range(n)] if pattern == 'noise' else [(i*47+i//w) & 4095 for i in range(n)])
            raw = struct.pack('<%dH' % n,*vals)
            enc = [a.candidate,'video-encode','dirac',pix,str(w),str(h)]
            dec = [a.candidate,'video-decode','dirac',pix,str(w),str(h)]
            encoded = run(enc,raw)
            variants = [('native',encoded)]
            if w == 128:
                for filt,depth in [('9_7',1),('5_3',2),('haar_noshift',3),('haar',4)]:
                    variants.append((f'{filt}-d{depth}',run([
                        a.ffmpeg,'-v','error','-xerror','-f','rawvideo','-pix_fmt',pix,'-s',f'{w}x{h}',
                        '-framerate','25','-i','pipe:','-frames:v','1','-c:v','vc2','-strict','-2','-b:v','3M',
                        '-wavelet_type',filt,'-wavelet_depth',str(depth),'-f','dirac','pipe:'],raw)))
            for producer,wire in variants:
                metadata = json.loads(run([a.ffprobe,'-v','error','-f','dirac','-show_streams','-of','json','pipe:'],wire))['streams'][0]
                assert (metadata['codec_name'],metadata['width'],metadata['height'],metadata['pix_fmt']) == ('dirac',w,h,pix)
                ref = run([a.ffmpeg,'-v','error','-xerror','-f','dirac','-i','pipe:','-frames:v','1','-pix_fmt',pix,'-f','rawvideo','pipe:'],wire)
                assert len(ref) == len(raw) and run(dec,wire) == ref,(pix,w,h,pattern,producer)
                if producer == 'native':
                    assert raw == ref,(pix,w,h,pattern)
                for bad in (wire[:-1], wire+b'\0'):
                    run(dec,bad,True);rejects += 1
                run([a.candidate,'video-decode','dirac','yuv420p10le',str(w),str(h)],wire,True);rejects += 1
                cases.append(dict(pix=pix,width=w,height=h,pattern=pattern,producer=producer,
                                  wire_sha256=sha(wire),decoded_sha256=sha(ref)))
            for bad in (raw[:-1],raw+b'\0',b'\0\x10'+raw[2:]):
                run(enc,bad,True);rejects += 1
print(json.dumps(dict(profile='VC-2 HQ progressive 25fps YUV420P12LE/YUV444P12LE',
                      positive=len(cases),reject_count=rejects,cases=cases,
                      candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha),indent=2))
