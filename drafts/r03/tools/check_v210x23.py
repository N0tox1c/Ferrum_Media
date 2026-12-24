"""Cross-check v210x full-range 10-bit component transport with pinned FFmpeg."""
import argparse,hashlib,json,pathlib,subprocess,struct
p=argparse.ArgumentParser()
for k in ('candidate','ffmpeg','candidate-sha','ffmpeg-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(p):return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()
pin='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
if sha(a.ffmpeg)!=pin or a.ffmpeg_sha!=pin or sha(a.candidate)!=a.candidate_sha:raise SystemExit('binary hash mismatch')
def run(argv,b=b''):
    r=subprocess.run(argv,input=b,capture_output=True,timeout=30)
    if r.returncode:raise RuntimeError(r.stderr.decode(errors='replace'))
    return r.stdout
common=[a.ffmpeg,'-nostdin','-v','error']
version=run([a.ffmpeg,'-version']).decode().splitlines()[0]
if not version.startswith('ffmpeg version 9.1 '):raise RuntimeError(version)
cases=[]
for w,h in [(6,1),(12,2),(48,4),(60,11),(1920,3),(4092,1)]:
    y=[(i*53+7)%1024 for i in range(w*h)]
    u=[(i*17+2)%1024 for i in range(w*h//2)]
    v=[(i*27+1)%1024 for i in range(w*h//2)]
    packed=bytearray()
    for i in range(w*h//6):
        Y=y[6*i:6*i+6]; U=u[3*i:3*i+3]; V=v[3*i:3*i+3]
        for x in [(U[0],Y[0],V[0]),(Y[1],U[1],Y[2]),(V[1],Y[3],U[2]),(Y[4],V[2],Y[5])]:
            packed.extend(struct.pack('>I',x[0]<<22|x[1]<<12|x[2]<<2))
    expected=struct.pack('<'+'H'*(2*w*h),*(y+u+v))
    ferrum=run([a.candidate,'video-decode','v210x','yuv422p10le',str(w),str(h)],packed)
    ref=run(common+['-f','v210x','-video_size',f'{w}x{h}','-i','pipe:0','-frames:v','1','-pix_fmt','yuv422p10le','-f','rawvideo','pipe:1'],packed)
    if ferrum!=expected or ref!=expected:raise RuntimeError('v210x raster mismatch')
    cases.append({'size':[w,h],'bytes':len(ferrum),'raster_sha256':hashlib.sha256(ferrum).hexdigest()})
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'reference_version':version,'passed':len(cases),'cases':cases},indent=2))
