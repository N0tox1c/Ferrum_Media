#!/usr/bin/env python3
"""Independent FFmpeg 9.1 configured FFV1 v3 single-slice YUV420p8 keyframe decode."""
from pathlib import Path
import argparse,hashlib,json,random,subprocess,tempfile,struct
def sha(x):return hashlib.sha256(x).hexdigest()
def need(ok,msg):
    if not ok:raise ValueError(msg)
def run(c,data=None,ok=True):
    p=subprocess.run(list(map(str,c)),input=data,stdout=subprocess.PIPE,stderr=subprocess.PIPE,timeout=60)
    need((p.returncode==0)==ok,(c[1:],p.returncode,p.stderr[:500]))
    if not ok:need(p.returncode>0 and not p.stdout,'nonclean rejection')
    return p.stdout
def cfg_pkt(ff,fp,path,w,h,raw,*,coder='range_def',crc=1,slices=1,frames=1,g=1):
    run([ff,'-v','error','-y','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r',25,'-i','pipe:0','-frames:v',frames,'-c:v','ffv1','-level',3,'-coder',coder,'-slicecrc',crc,'-slices',slices,'-g',g,'-threads',1,path],raw)
    probe=json.loads(run([fp,'-v','error','-show_entries','stream=codec_name,width,height,pix_fmt,extradata,extradata_size:packet=pts,flags,pos,size','-show_data','-of','json',path]))
    st,=probe['streams'];need((st['codec_name'],st['width'],st['height'],st['pix_fmt'])==('ffv1',w,h,'yuv420p'),'reference descriptor')
    config=bytes.fromhex(''.join(l.split(':',1)[1].split('  ',1)[0].strip().replace(' ','') for l in st['extradata'].strip().splitlines()));need(len(config)==int(st['extradata_size']),'configuration extent')
    f=path.read_bytes();ps=[]
    for p in probe['packets']:
        at,size=int(p['pos']),int(p['size']);need(at>=0 and 0<size<=len(f)-at,'packet bounds');ps.append((p['flags'],f[at:at+size]))
    return config,ps
def pack(c,p):return struct.pack('>I',len(c))+c+p
def crc(data):
    v=0
    for b in data:
        v^=b<<24
        for _ in range(8):v=((v<<1)^(0x04c11db7 if v&0x80000000 else 0))&0xffffffff
    return v
def repaired(data):return data+crc(data).to_bytes(4,'big')
def main():
    a=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        a.add_argument('--'+n,required=True,type=Path);a.add_argument('--'+n+'-sha',required=True)
    a=a.parse_args();fm,ff,fp=[getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')]
    hashes={n:sha(p.read_bytes()) for n,p in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]}
    for n,v in hashes.items():need(v==getattr(a,n+'_sha'),'binary pin')
    for p in (ff,fp):need(run([p,'-version']).splitlines()[0].startswith((p.name+' version 9.1 ').encode()),'wrong oracle')
    cases=[];neg=[]
    with tempfile.TemporaryDirectory(prefix='ffv1-v3-41-') as td:
        path=Path(td)/'reference.avi'
        for w,h in [(16,16),(33,29),(64,48),(129,97),(256,144)]:
            n=w*h+2*((w+1)//2)*((h+1)//2);rng=random.Random(9383+w)
            raw=bytes((17+i*31+i//w*7)%256 if i%7 else rng.randrange(256) for i in range(n))
            c,ps=cfg_pkt(ff,fp,path,w,h,raw);(flags,p),=ps;need('K'in flags,'reference keyframe')
            need(len(p)>=8 and int.from_bytes(p[-8:-5],'big')==len(p)-8 and p[-5]==0 and crc(p)==0 and crc(c)==0,'single-slice CRC framing')
            cmd=[fm,'ffv1-v3-single-decode41',w,h]
            got=run(cmd,pack(c,p))
            ref=run([ff,'-v','error','-xerror','-err_detect','explode','-i',path,'-frames:v',1,'-pix_fmt','yuv420p','-c:v','rawvideo','-threads',1,'-f','rawvideo','pipe:1'])
            need(got==ref==raw,'lossless reference and native mismatch')
            cases.append(dict(w=w,h=h,samples=len(raw),config_sha=sha(c),packet_sha=sha(p),pcm_sha=sha(raw)))
            bad=bytearray(c);bad[-1]^=1
            q=bytearray(p);q[len(p)//2]^=1
            err=bytearray(p[:-4]);err[-1]=1
            for name,b in [('config-crc',pack(bad,p)),('packet-crc',pack(c,q)),('truncate',pack(c,p[:-1])),('trailing-packet',pack(c,p+b'\0')),('slice-status',pack(c,repaired(bytes(err)))),('config-padding',pack(repaired(c[:-4]+b'\0'*8),p))]:
                run(cmd,b,False);neg.append((w,h,name))
        for name,options in [('crc-disabled',dict(crc=0)),('multiple-slices',dict(slices=4)),('custom-coder',dict(coder='range_tab'))]:
            c2,ps=cfg_pkt(ff,fp,path,w,h,raw,**options);run(cmd,pack(c2,ps[0][1]),False);neg.append(name)
        c2,ps=cfg_pkt(ff,fp,path,w,h,raw*2,frames=2,g=2);need(len(ps)==2 and 'K' not in ps[1][0],'reference nonkey required')
        run(cmd,pack(c2,ps[1][1]),False);neg.append('nonkey')
        run([fm,'ffv1-v3-single-decode41',2048,1024],pack(c,p),False);neg.append('oversized shape')
    print(json.dumps(dict(profile='FFV1 v3 range-default single-slice CRC keyframe YUV420p8 D',hashes=hashes,cases=cases,rejected=neg,samples=sum(x['samples'] for x in cases)),indent=2))
if __name__=='__main__':main()
