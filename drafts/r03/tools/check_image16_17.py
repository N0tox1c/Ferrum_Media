"""Cross-read full-range 16-bit Gray/RGB PNM and Gray/RGB/RGBA PNG.
Both LE/BE canonical raw-frame formats, BE wire, independent pinned FFmpeg."""
import argparse,hashlib,json,pathlib,subprocess
p=argparse.ArgumentParser()
for key in ['candidate','ffmpeg','candidate-sha','ffmpeg-sha','png-ffmpeg','png-ffmpeg-sha']:p.add_argument('--'+key,required=True)
a=p.parse_args()
def sha(p):return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()
pins={'ffmpeg':'fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651','png_ffmpeg':'5669c5ca7d6a3143a68f44ea261c2f0e5c19a1d2cb6d9484f28df5c5901b491a'}
for k,pin in pins.items():
 if sha(getattr(a,k))!=pin or getattr(a,k+'_sha')!=pin:raise SystemExit('reference binary hash mismatch')
if sha(a.candidate)!=a.candidate_sha:raise SystemExit('candidate binary hash mismatch')
def run(argv,b=b''):
 r=subprocess.run(argv,input=b,capture_output=True,timeout=30)
 if r.returncode:raise RuntimeError(r.stderr.decode(errors='replace'))
 return r.stdout
for k in pins:
 if not run([getattr(a,k),'-version']).decode().splitlines()[0].startswith('ffmpeg version 9.1 '):raise RuntimeError('version')
cases=[]
for codec,formats in [('pgm',[('gray16',1)]),('ppm',[('rgb48',3)]),('png',[('gray16',1),('rgb48',3),('rgba64',4)])]:
 ff=a.png_ffmpeg if codec=='png' else a.ffmpeg
 common=[ff,'-nostdin','-v','error']
 for prefix,ch in formats:
  for endian in ['le','be']:
   fmt=prefix+endian
   for w,h in [(1,1),(17,19),(64,13)]:
    v=[(0,65535,0x0a23,0x235c,0x00ff,0xff00)[i] if i<6 else (i*7919+i//9*65521)%65536 for i in range(w*h*ch)]
    raw=b''.join(x.to_bytes(2,'little' if endian=='le' else 'big') for x in v)
    def cand(op,data):return run([a.candidate,'video-'+op,codec,fmt,str(w),str(h)],data)
    native=cand('encode',raw)
    ref=run(common+['-f','rawvideo','-pixel_format',fmt,'-video_size',f'{w}x{h}','-i','pipe:0','-frames:v','1','-threads','1','-aspect',f'{w}:{h}','-c:v',codec,'-f','image2pipe','pipe:1'],raw)
    ref_read=run(common+['-f','image2pipe','-frame_size',str(len(native)),'-c:v',codec,'-i','pipe:0','-frames:v','1','-pix_fmt',fmt,'-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'],native)
    for op,actual in [('native-decodes-reference',cand('decode',ref)),('reference-decodes-native',ref_read)]:
      if actual!=raw:raise RuntimeError(f'{codec}:{fmt}:{w}x{h}:{op}: pixel mismatch')
      cases.append({'codec':codec,'fmt':fmt,'width':w,'height':h,'operation':op,'samples':len(v),'raster_sha256':hashlib.sha256(raw).hexdigest()})
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pins,'passed':len(cases),'cases':cases},indent=2))
