"""Cross-check chomp and exact-prefix remove_extra against pinned FFmpeg9.1."""
import argparse,hashlib,json,pathlib,re,struct,subprocess,tempfile
p=argparse.ArgumentParser()
for k in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(p):return hashlib.sha256(pathlib.Path(p).read_bytes()).hexdigest()
pins=('fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651','4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154')
if (sha(a.ffmpeg),sha(a.ffprobe))!=pins or (a.ffmpeg_sha,a.ffprobe_sha)!=pins or sha(a.candidate)!=a.candidate_sha:raise SystemExit('binary hash mismatch')
def run(argv,b=b''):
    r=subprocess.run(argv,input=b,capture_output=True,timeout=30)
    if r.returncode:raise RuntimeError(r.stderr.decode(errors='replace'))
    return r.stdout
common=[a.ffmpeg,'-nostdin','-v','error']
version=run([a.ffmpeg,'-version']).decode().splitlines()[0]
if not version.startswith('ffmpeg version 9.1 '):raise RuntimeError(version)
cases=[]
for i,raw in enumerate([b'\0',b'\0'*256,b'\x01',b'\0\x01\0\x02\0\0',bytes(range(256)),bytes(range(256))+bytes(200),b'\xff'*1019+bytes(5)]):
    ferrum=run([a.candidate,'chomp'],raw)
    oracle=run(common+['-f','data','-i','pipe:0','-map','0','-c','copy','-bsf:d','chomp','-f','data','pipe:1'],raw)
    if ferrum!=oracle or ferrum!=raw.rstrip(b'\0'):raise RuntimeError('chomp mismatch')
    cases.append({'filter':'chomp','case':i,'input_bytes':len(raw),'output_bytes':len(ferrum),'sha256':hashlib.sha256(ferrum).hexdigest()})
def hexdump(text):
    return b''.join(bytes.fromhex(re.split(r'\s{2,}',l.split(':',1)[1].strip(),maxsplit=1)[0].replace(' ','')) for l in text.splitlines() if ':' in l)
with tempfile.TemporaryDirectory() as d:
    for size,gop in [(32,2),(48,3)]:
        raw=bytes((i//7)%256 for i in range(size*size*3//2*7))
        mkv=pathlib.Path(d)/(str(size)+'.mkv');stripped=pathlib.Path(d)/(str(size)+'-stripped.mkv')
        run(common+['-f','rawvideo','-pix_fmt','yuv420p','-s',f'{size}x{size}','-framerate','25','-i','pipe:0','-c:v','mpeg2video','-flags','+global_header','-g',str(gop),'-bf','0','-threads','1',str(mkv)],raw)
        run(common+['-i',str(mkv),'-map','0:v:0','-c','copy','-bsf:v','extract_extradata=remove=1',str(stripped)])
        for path in (mkv,stripped):
            j=json.loads(run([a.ffprobe,'-v','error','-select_streams','v:0','-show_entries','stream=codec_name,extradata:packet=flags,size,data','-show_data','-of','json',str(path)]))
            extra=hexdump(j['streams'][0]['extradata']);packets=j['packets']
            prefixed=sum(hexdump(p['data']).startswith(extra) for p in packets)
            if len(packets)!=7 or not extra or (path==mkv)!=(prefixed>0):raise RuntimeError('MPEG-2 fixture misses prefix branch')
            for freq,native in [('all','all'),('keyframe','key')]:
                actual=[run([a.candidate,'mpeg2-remove-extra',native,'1' if 'K' in p['flags'] else '0'],struct.pack('>I',len(extra))+extra+hexdump(p['data'])) for p in packets]
                hashes=run(common+['-i',str(path),'-map','0:v:0','-c','copy','-bsf:v','remove_extra=freq='+freq+',setts=pts=N:dts=N:duration=1','-f','framehash','-hash','sha256','pipe:1']).decode().splitlines()
                expected=[(int(l.split(',')[-2].strip()),l.split(',')[-1].strip()) for l in hashes if l and not l.startswith('#')]
                if [(len(p),hashlib.sha256(p).hexdigest()) for p in actual]!=expected:raise RuntimeError('remove_extra mismatch')
                cases.append({'filter':'remove_extra','size':size,'frequency':freq,'prefixed':prefixed,'packets':len(actual),'output_bytes':sum(map(len,actual)),'sha256':hashlib.sha256(b''.join(actual)).hexdigest()})
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pins[0],'reference_ffprobe_sha256':pins[1],'reference_version':version,'passed':len(cases),'cases':cases},indent=2))
