import os,subprocess,hashlib,sys,json
from pathlib import Path
w,h=5,3
# Manual tight-length table; independent of Rust's plane_shape.
full=w*h
chroma420=((w+1)//2)*((h+1)//2);chroma422=((w+1)//2)*h
y420=full+2*chroma420;y422=full+2*chroma422;y444=3*full
entries={
'gray':full,'gray16le':2*full,'gray16be':2*full,'rgb24':3*full,'bgr24':3*full,'rgba':4*full,'bgra':4*full,
'yuv420p':y420,'yuv422p':y422,'yuv444p':y444,'nv12':y420,'nv21':y420,
'p010le':2*y420,'p016le':2*y420,'p016be':2*y420,'yuva420p':y420+full}
for name,n in [('rgb48',6*full),('rgba64',8*full),('yuv420p10',2*y420),('yuv420p12',2*y420),('yuv420p16',2*y420),
               ('yuv422p10',2*y422),('yuv444p12',2*y444),('yuv444p16',2*y444),('yuva420p10',2*(y420+full)),('yuva444p16',2*(y444+full))]:
    for endian in ['le','be']:entries[name+endian]=n
assert len(entries)==36
def invoke(args,b):
    return subprocess.run(args,input=b,capture_output=True,timeout=10)
def digest(b):return hashlib.sha256(b).hexdigest()
kind=sys.argv[1]
bin=Path(sys.argv[2]).resolve()
for name,n in entries.items():
    b=bytes((201+7*i)%256 for i in range(n))
    if kind=='reference':
        p=invoke([bin,'-v','error','-nostdin','-f','rawvideo','-pixel_format',name,'-video_size',f'{w}x{h}',
                  '-i','pipe:0','-frames:v','1','-c:v','rawvideo','-pix_fmt',name,'-threads:v','1','-f','rawvideo','pipe:1'],b)
        d={"pixel":name,"inputSHA":digest(b),"outputSHA":digest(p.stdout),"length":n,"exit":p.returncode,"equal":p.stdout==b,"stderr":p.stderr.decode()[:500]}
    else:
        results={}
        for op in ['video-encode','video-decode']:
            p=invoke([bin,op,'rawvideo',name,str(w),str(h)],b)
            results[op]={'equal':p.stdout==b,'exit':p.returncode,'stderr':p.stderr.decode()[:300]}
            assert p.returncode==0 and p.stdout==b and not p.stderr,(name,op,p.stderr)
        d={'pixel':name,'inputSHA':digest(b),'length':n,'result':results}
    print(json.dumps(d,sort_keys=True))
