"""Cross-read unsigned Gray16 and RGB48, raw/PackBits, byte-order variants.
FFmpeg 9.1 emits little endian; independent handcrafted big-endian raw IFD."""
import argparse,hashlib,json,pathlib,subprocess,tempfile,struct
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
def big(w,h,c,raw):
    assert len(raw)==w*h*c*2
    n=10; aux=8+2+12*n+4; off=aux+(6 if c==3 else 0)
    tags=[(256,4,1,w),(257,4,1,h),(258,3,c,aux if c==3 else 16),(259,3,1,1),(262,3,1,1 if c==1 else 2),(273,4,1,off),(277,3,1,c),(278,4,1,h),(279,4,1,len(raw)),(284,3,1,1)]
    return b'MM\x00*\x00\x00\x00\x08'+struct.pack('>H',n)+b''.join(struct.pack('>HHI',tag,t,count)+(struct.pack('>H',v)+b'\0\0' if t==3 and count==1 else struct.pack('>I',v)) for tag,t,count,v in tags)+b'\0'*4+(b'\0\x10'*3 if c==3 else b'')+raw
def swap(raw):return b''.join(raw[i:i+2][::-1] for i in range(0,len(raw),2))
def refdecode(fmt,data):
    with tempfile.NamedTemporaryFile(suffix='.tif') as f:
        f.write(data);f.flush()
        return run(common+['-i',f.name,'-frames:v','1','-pix_fmt',fmt,'-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'])
for prefix,c in [('gray16',1),('rgb48',3)]:
 for order in ['le','be']:
  fmt=prefix+order
  for w,h in [(1,1),(17,19),(129,7)]:
    values=[0xffff if i//(w*c)%3==0 else (i*7919+i//9*65521)%65536 for i in range(w*h*c)]
    raw=b''.join(v.to_bytes(2,'little' if order=='le' else 'big') for v in values)
    def cand(op,data):return run([a.candidate,'video-'+op,'tiff',fmt,str(w),str(h)],data)
    def record(label,actual):
      if actual!=raw:raise RuntimeError('pixel mismatch '+fmt+' '+label)
      cases.append({'fmt':fmt,'width':w,'height':h,'operation':label,'samples':len(values),'raster_sha256':hashlib.sha256(raw).hexdigest()})
    native=cand('encode',raw)
    record('reference-decodes-native',refdecode(fmt,native))
    for mode in ['packbits','raw']:
      ref=run(common+['-f','rawvideo','-pix_fmt',prefix+'le','-s',f'{w}x{h}','-i','pipe:0','-frames:v','1','-threads','1','-flags:v','+bitexact','-c:v','tiff','-compression_algo',mode,'-f','image2pipe','pipe:1'],raw if order=='le' else swap(raw))
      record('native-decodes-reference-'+mode,cand('decode',ref))
    be=big(w,h,c,raw if order=='be' else swap(raw))
    record('both-decode-independent-be',cand('decode',be))
    if refdecode(fmt,be)!=raw:raise RuntimeError('independent BE reference mismatch')
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'reference_version':version,'passed':len(cases),'cases':cases},indent=2))
