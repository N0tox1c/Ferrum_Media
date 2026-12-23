#!/usr/bin/env python3
"""VP9 Profile1/3 non-420 planar shown-key and low-delay I/P differential."""
import argparse,hashlib,json,struct,subprocess
from pathlib import Path
p=argparse.ArgumentParser()
for n in ('candidate','ffmpeg','ffprobe','fixture-generator'):
    p.add_argument('--'+n,required=True,type=Path);p.add_argument('--'+n+'-sha',required=True)
p.add_argument('--profile',required=True,choices=('422','444','44412','42210'))
a=p.parse_args()
fmt={'422':'yuv422p','444':'yuv444p','44412':'yuv444p12le','42210':'yuv422p10le'}[a.profile]
depth=12 if a.profile=='44412' else 10 if a.profile=='42210' else 8
codec_profile=3 if depth>8 else 1
scale=1<<(depth-8)
subx=1 if a.profile in ('422','42210') else 0
keymask=2 if codec_profile==3 else 4
def sha(b):return hashlib.sha256(b).hexdigest()
pins={n:sha(getattr(a,n).read_bytes()) for n in ('candidate','ffmpeg','ffprobe','fixture_generator')}
for n,v in pins.items():
    if v!=getattr(a,n+'_sha'):raise ValueError('binary hash '+n)
if pins['ffmpeg']!='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651' or pins['ffprobe']!='4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154' or pins['fixture_generator']!='51ed6e2755d9e0a99607670e0783784be02bde417c933e7fc41ec5693b450983':raise ValueError('unqualified binaries')
def run(argv,data=b'',ok=True):
    r=subprocess.run(list(map(str,argv)),input=data,capture_output=True,timeout=120)
    if ok and r.returncode:raise ValueError(str(argv)+' '+r.stderr.decode(errors='replace')[:400])
    if not ok and (r.returncode<=0 or r.stdout):raise ValueError('unexpected success or unclean rejection')
    return r.stdout
for n in ('ffmpeg','ffprobe'):
    if not run([getattr(a,n),'-version']).startswith((n+' version 9.1 ').encode()):raise ValueError('wrong version')
def frame(w,h,t):
    cw=(w+subx)>>subx
    values=[16*scale+((x*dx+y*dy+t*7+((x+t)%17<3)*16)*scale+(x+y+t)%scale)%span
        for pw,ph,span,dx,dy in [(w,h,205*scale,3,7),(cw,h,210*scale,5,2),(cw,h,210*scale,1,13)]
        for y in range(ph) for x in range(pw)]
    return bytes(values) if depth==8 else struct.pack('<'+'H'*len(values),*values)
def pack(ps):return b''.join(struct.pack('>I',len(p))+p for p in ps)
cases=[];rejected=[]
for w,h,n,g,lossless in [(16,16,1,1,1),(33,29,1,1,0),(64,48,1,1,0),(129,97,1,1,1),
                          (16,16,2,8,1),(64,64,8,8,0),(94,66,13,5,0),(128,96,10,7,1),(320,240,9,8,0)]:
    raw=b''.join(frame(w,h,t) for t in range(n))
    ivf=run([a.fixture_generator,'-v','error','-f','rawvideo','-pix_fmt',fmt,'-s',f'{w}x{h}','-r',25,'-i','pipe:0','-frames:v',n,
           '-profile:v',codec_profile,'-pix_fmt',fmt,'-colorspace','bt470bg','-color_range','tv','-c:v','libvpx-vp9',
           '-threads','1','-row-mt','0','-auto-alt-ref','0','-lag-in-frames','0','-g',g,'-lossless',lossless,'-b:v','0','-crf',0 if lossless else 30,'-f','ivf','pipe:1'],raw)
    if ivf[:4]!=b'DKIF' or ivf[8:12]!=b'VP90' or struct.unpack_from('<HH',ivf,12)!=(w,h):raise ValueError('IVF layout')
    ps=[];off=32
    while off<len(ivf):
        k,t=struct.unpack_from('<IQ',ivf,off);off+=12;b=ivf[off:off+k];off+=k
        if not k or len(b)!=k or t!=len(ps):raise ValueError('packet bounds')
        ps.append(b)
    if len(ps)!=n:raise ValueError('packet count')
    probe=json.loads(run([a.ffprobe,'-v','error','-show_entries','stream=profile,pix_fmt:packet=pts,flags','-of','json','-f','ivf','-i','pipe:0'],ivf))
    s,=probe['streams']
    if (s['profile'],s['pix_fmt'])!=(f'Profile {codec_profile}',fmt):raise ValueError(s)
    keys=[i for i,p in enumerate(probe['packets']) if 'K' in p['flags']]
    if keys!=[i for i,p in enumerate(ps) if not p[0]&keymask] or keys[0]!=0 or (n>1 and len(keys)==n):raise ValueError('invalid key/P')
    exp=run([a.ffmpeg,'-v','error','-threads','1','-c:v','vp9','-f','ivf','-i','pipe:0','-frames:v',n,'-pix_fmt',fmt,'-f','rawvideo','pipe:1'],ivf)
    if lossless and exp!=raw:raise ValueError('lossless oracle mismatch')
    cmd=[a.candidate,'video-decode','vp9',fmt,w,h] if n==1 else [a.candidate,'vp9-sequence-decode-'+a.profile,w,h,n]
    actual=run(cmd,ps[0] if n==1 else pack(ps))
    if actual!=exp or len(actual)!=len(raw):
        vals=exp if depth==8 else struct.unpack('<'+'H'*(len(exp)//2),exp);got=actual if depth==8 else struct.unpack('<'+'H'*(len(actual)//2),actual)
        raise ValueError(f'pixel mismatch {w}x{h} n={n} lossless={lossless} peak={max((abs(x-y) for x,y in zip(vals,got)),default=-1)}')
    cases.append({'width':w,'height':h,'frames':n,'key_frames':keys,'inter_frames':n-len(keys),'bytes':len(exp),'lossless':bool(lossless),'sha256':sha(actual)})
    if n==1 and w==16:
        run([a.candidate,'video-decode','vp9','yuv420p',w,h],ps[0],False);rejected.append('non-420 stream negotiated 420')
        run([a.candidate,'video-decode','vp9','yuv422p' if a.profile!='422' else 'yuv444p',w,h],ps[0],False);rejected.append('chroma or bit depth differs')
    if n==8:
        for name,c,buf in [('leading inter',1,pack([ps[1]])),('truncated',n,pack(ps)[:-1]),('trailing',n,pack(ps)+b'x')]:
            run([a.candidate,'vp9-sequence-decode-'+a.profile,w,h,c],buf,False);rejected.append(name)
print(json.dumps({'status':'PASS_BOUNDED','binaries':pins,'passed':len(cases),'cases':cases,'rejected':rejected},indent=2))
