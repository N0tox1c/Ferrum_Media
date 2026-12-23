"""Lossless P4 cross-read: each endpoint independently checks native bit packing."""
import argparse, hashlib, json, pathlib, subprocess
p=argparse.ArgumentParser()
for k in ('candidate','ffmpeg','candidate-sha','ffmpeg-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(p):return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()
ref='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
if sha(a.ffmpeg)!=ref or a.ffmpeg_sha!=ref or sha(a.candidate)!=a.candidate_sha:raise SystemExit('binary hash mismatch')
def cmd(argv,raw):
    return subprocess.run(argv,input=raw,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=20,check=True).stdout
version=cmd([a.ffmpeg,'-version'],b'').decode().splitlines()[0]
if not version.startswith('ffmpeg version 9.1 '):raise ValueError(version)
ff=[a.ffmpeg,'-nostdin','-v','error']; cases=[]
for w,h,k in [(1,1,1),(1,3,2),(7,6,3),(8,9,4),(9,17,5),(65,33,6)]:
    stride=(w+7)//8; lanes=bytes(0 if ((x*x+17*y+5*x*y+k)%11)<6 else 255 for y in range(h) for x in range(w))
    pack=bytearray(stride*h)
    for y in range(h):
        for x in range(w):
            if lanes[y*w+x]==0:pack[y*stride+x//8]|=128>>(x%8)
    def candidate(op,inp):return cmd([a.candidate,'video-'+op,'pbm','gray',str(w),str(h)],inp)
    encoded=candidate('encode',lanes)
    got=cmd(ff+['-f','image2pipe','-c:v','pbm','-i','pipe:0','-frames:v','1','-pix_fmt','monow','-f','rawvideo','pipe:1'],encoded)
    if len(got)!=len(pack) or any((got[y*stride+x//8]^pack[y*stride+x//8])&(128>>(x%8)) for y in range(h) for x in range(w)):raise ValueError('native encode differs')
    refpkt=cmd(ff+['-f','rawvideo','-pixel_format','monow','-video_size',f'{w}x{h}','-i','pipe:0','-frames:v','1','-c:v','pbm','-f','image2pipe','pipe:1'],bytes(pack))
    if candidate('decode',refpkt)!=lanes:raise ValueError('native decode differs')
    for op in ('encode','decode'):cases.append({'width':w,'height':h,'operation':op,'pixels':w*h,'gray_sha256':hashlib.sha256(lanes).hexdigest()})
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':ref,'reference_version':version,'passed':len(cases),'cases':cases},indent=2))
