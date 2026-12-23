"""Both-direction Sun raster cross-reads. Native encoded byte-RLE;
independent 9.1 encoding in raw and byte-RLE modes. No conversion."""
import argparse, hashlib, json, pathlib, struct, subprocess

p=argparse.ArgumentParser()
for key in ['candidate','ffmpeg','candidate-sha','ffmpeg-sha']: p.add_argument('--'+key,required=True)
a=p.parse_args()
def sha(path): return hashlib.sha256(pathlib.Path(path).read_bytes()).hexdigest()
pin='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
if sha(a.ffmpeg)!=pin or a.ffmpeg_sha!=pin or sha(a.candidate)!=a.candidate_sha: raise SystemExit('binary hash mismatch')
def run(argv,b=b''):
    return subprocess.run(argv,input=b,capture_output=True,timeout=30,check=True).stdout
version=run([a.ffmpeg,'-version']).decode().splitlines()[0]
if not version.startswith('ffmpeg version 9.1 '): raise RuntimeError(version)
common=[a.ffmpeg,'-nostdin','-v','error']
cases=[]
for fmt,d in [('gray',1),('bgr24',3)]:
    for w,h in [(1,1),(17,19),(258,3)]:
        raw=bytes((128 if (i%(w*d)<max(1,w*d-9) and i//(w*d)%3==0) else
                   (i*37+i//4*17+10)%256) for i in range(w*h*d))
        def cand(op,data):return run([a.candidate,'video-'+op,'sunrast',fmt,str(w),str(h)],data)
        def record(op,actual):
            if actual!=raw:raise RuntimeError('pixel mismatch: '+op)
            cases.append({'fmt':fmt,'width':w,'height':h,'operation':op,'components':len(raw),'raster_sha256':hashlib.sha256(raw).hexdigest()})
        native=cand('encode',raw)
        if struct.unpack('>8I',native[:32])!=(0x59a66a95,w,h,d*8,len(native)-32,2,0,0): raise RuntimeError('bad native header')
        record('reference-decodes-native-rle',run(common+['-f','image2pipe','-frame_size',str(len(native)),'-c:v','sunrast','-i','pipe:0','-frames:v','1','-pix_fmt',fmt,'-f','rawvideo','pipe:1'],native))
        for mode in [0,1]:
            encoded=run(common+['-f','rawvideo','-pixel_format',fmt,'-video_size',f'{w}x{h}','-i','pipe:0','-frames:v','1','-c:v','sunrast','-rle',str(mode),'-f','image2pipe','pipe:1'],raw)
            record('native-decodes-reference-'+('rle' if mode else 'standard'),cand('decode',encoded))
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'reference_version':version,'passed':len(cases),'cases':cases},indent=2))
