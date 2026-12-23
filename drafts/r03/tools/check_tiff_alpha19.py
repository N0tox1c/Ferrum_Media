"""Cross-read straight RGBA8/RGBA64 LE/BE, raw and PackBits TIFF.
Explicit unassociated alpha preserves even samples at zero alpha."""
import argparse,hashlib,json,pathlib,subprocess,tempfile
p=argparse.ArgumentParser()
for key in ['candidate','ffmpeg','candidate-sha','ffmpeg-sha']:p.add_argument('--'+key,required=True)
a=p.parse_args()
def sha(p):return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()
pin='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
if sha(a.ffmpeg)!=pin or a.ffmpeg_sha!=pin or sha(a.candidate)!=a.candidate_sha:raise SystemExit('binary hash mismatch')
def run(argv,b=b''):
    r=subprocess.run(argv,input=b,capture_output=True,timeout=30)
    if r.returncode:raise RuntimeError(r.stderr.decode(errors='replace'))
    return r.stdout
version=run([a.ffmpeg,'-version']).decode().splitlines()[0]
if not version.startswith('ffmpeg version 9.1 '):raise RuntimeError(version)
common=[a.ffmpeg,'-nostdin','-v','error']; cases=[]
def swap(raw):return b''.join(raw[i:i+2][::-1] for i in range(0,len(raw),2))
def refdecode(fmt,data):
    with tempfile.NamedTemporaryFile(suffix='.tif') as f:
        f.write(data);f.flush()
        return run(common+['-i',f.name,'-frames:v','1','-pix_fmt',fmt,'-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'])
for fmt,depth in [('rgba',1),('rgba64le',2),('rgba64be',2)]:
 for w,h in [(1,1),(17,19),(129,7)]:
    maxv=(1<<(8*depth))-1
    values=[maxv if i//(w*4)%3==0 else (i*7919+i//9*65521)% (maxv+1) for i in range(w*h*4)]
    for i in range(3,len(values),16): values[i]=0
    raw=b''.join(v.to_bytes(depth,'big' if fmt.endswith('be') else 'little') for v in values)
    def cand(op,data):return run([a.candidate,'video-'+op,'tiff',fmt,str(w),str(h)],data)
    def record(label,actual):
      if actual!=raw:raise RuntimeError('pixel mismatch '+fmt+' '+label)
      cases.append({'fmt':fmt,'width':w,'height':h,'operation':label,'samples':len(values),'raster_sha256':hashlib.sha256(raw).hexdigest()})
    native=cand('encode',raw)
    record('reference-decodes-native',refdecode(fmt,native))
    for mode in ['packbits','raw']:
      ref=run(common+['-f','rawvideo','-pix_fmt','rgba' if depth==1 else 'rgba64le','-s',f'{w}x{h}','-i','pipe:0','-frames:v','1','-threads','1','-flags:v','+bitexact','-c:v','tiff','-compression_algo',mode,'-f','image2pipe','pipe:1'],swap(raw) if fmt.endswith('be') else raw)
      record('native-decodes-reference-'+mode,cand('decode',ref))
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'reference_version':version,'passed':len(cases),'cases':cases},indent=2))
