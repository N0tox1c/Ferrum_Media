"""XPM3 exact RGBA8 decoder, independent lexical fixtures and pinned FFmpeg9.1."""
import argparse,hashlib,json,pathlib,subprocess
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
def packet(w,h,cpp,keys,colors,rows):
    data=[f'{w} {h} {len(keys)} {cpp}']+[f'{k} c {c}' for k,c in zip(keys,colors)]+rows
    return ('/* XPM */\nstatic const char *img[] = {\n'+',\n'.join('"'+x+'"' for x in data)+'\n};\n').encode()
for cpp,w,h,keys in [(1,3,2,['a',' ','.']),(2,17,19,['aa',' b','..','xy']),(3,129,3,['abc',' bd','. x','123']),(2,7,5,['ax',' a','..','12'])]:
    rgba=[(0x12,0x34,0x56,255),(0xab,0xcd,0xef,255),(0,0,0,0),(255,0,128,255)][:len(keys)]
    colors=[('#%02X%02X%02X'%c[:3] if c[3] else 'None') for c in rgba]
    indices=[(i*5+i//w)%len(keys) for i in range(w*h)]
    rows=[''.join(keys[i] for i in indices[y*w:(y+1)*w]) for y in range(h)]
    b=packet(w,h,cpp,keys,colors,rows)
    raw=bytes(x for j in indices for x in rgba[j])
    local=run([a.candidate,'video-decode','xpm','rgba',str(w),str(h)],b)
    ref=run(common+['-f','image2pipe','-frame_size',str(len(b)),'-c:v','xpm','-i','pipe:0','-frames:v','1','-pix_fmt','rgba','-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'],b)
    if local!=raw or ref!=raw:raise RuntimeError(f'XPM mismatch cpp{cpp}')
    cases.append({'width':w,'height':h,'cpp':cpp,'components':len(raw),'raster_sha256':hashlib.sha256(raw).hexdigest()})
rejected=[]
for label,b in [('duplicate',packet(1,1,1,['x','x'],['None','#123456'],['x'])),('undefined',packet(1,1,1,['x'],['None'],['y'])),('shorthex',packet(1,1,1,['x'],['#abc'],['x'])),('named',packet(1,1,1,['x'],['red'],['x'])),('trailing',packet(1,1,1,['x'],['None'],['x'])+b'int x;'),('bad-row',packet(1,1,1,['x'],['None'],['xx']))]:
    r=subprocess.run([a.candidate,'video-decode','xpm','rgba','1','1'],input=b,capture_output=True,timeout=30)
    if r.returncode==0 or r.stdout:raise RuntimeError('invalid XPM accepted: '+label)
    rejected.append(label)
print(json.dumps({'status':'PASS_BOUNDED','candidate_sha256':a.candidate_sha,'reference_sha256':pin,'reference_version':version,'passed':len(cases),'cases':cases,'rejected':rejected},indent=2))
