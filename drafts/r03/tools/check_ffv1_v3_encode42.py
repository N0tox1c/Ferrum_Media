#!/usr/bin/env python3
"""FFV1 v3 single-slice YUV420p8 CRC encoder differential crossread; AVI wrapping fixture only."""
from pathlib import Path
import argparse,hashlib,json,random,tempfile,struct,sys
sys.dont_write_bytecode=True
from check_ffv1_v3_41 import sha,need,run,pack,crc
from check_ffv1_11 import chunk
def avi(c,p,w,h):
    avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(p),w,h,0,0,0,0)
    strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',b'FFV1',0,0,0,0,1,25,0,1,len(p),0xffffffff,0,0,0,w,h)
    strf=struct.pack('<IiiHH4sIiiII',40+len(c),w,h,1,24,b'FFV1',w*h*3,0,0,0,0)+c
    hdrl=chunk(b'LIST',b'hdrl'+chunk(b'avih',avih)+chunk(b'LIST',b'strl'+chunk(b'strh',strh)+chunk(b'strf',strf)))
    return chunk(b'RIFF',b'AVI '+hdrl+chunk(b'LIST',b'movi'+chunk(b'00dc',p)))
def main():
    a=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        a.add_argument('--'+n,required=True,type=Path);a.add_argument('--'+n+'-sha',required=True)
    a=a.parse_args();fm,ff,fp=[getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')]
    hashes={n:sha(p.read_bytes()) for n,p in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]}
    for n,v in hashes.items():need(v==getattr(a,n+'_sha'),'binary pin')
    for p in (ff,fp):need(run([p,'-version']).splitlines()[0].startswith((p.name+' version 9.1 ').encode()),'wrong oracle')
    c=run([fm,'ffv1-v3-single-config42'],bytes([0]));need(4<=len(c)<=1024 and crc(c)==0,'generated config CRC/extent')
    need(run([fm,'ffv1-v3-single-config42'],bytes([0]))==c,'stable config')
    cases=[];neg=[]
    with tempfile.TemporaryDirectory(prefix='ffv1-v3-42-') as td:
        path=Path(td)/'native.avi'
        for w,h in [(16,16),(33,29),(64,48),(129,97),(256,144)]:
            n=w*h+2*((w+1)//2)*((h+1)//2);rng=random.Random(9383+w)
            for pattern,raw in [('mixed',bytes((17+i*31+i//w*7)%256 if i%7 else rng.randrange(256) for i in range(n))),('flat',bytes([0])*n)]:
                cmd=[fm,'ffv1-v3-single-encode42',w,h];p=run(cmd,pack(c,raw))
                need(9<=len(p)<=4*1024*1024 and int.from_bytes(p[-8:-5],'big')==len(p)-8 and p[-5]==0 and crc(p)==0,'single-slice CRC framing')
                path.write_bytes(avi(c,p,w,h));probe=json.loads(run([fp,'-v','error','-show_entries','stream=codec_name,width,height,pix_fmt,extradata,extradata_size:packet=pts,flags,pos,size','-show_data','-of','json',path]))
                st,=probe['streams'];need((st['codec_name'],st['width'],st['height'],st['pix_fmt'])==('ffv1',w,h,'yuv420p'),'FFprobe descriptor')
                conf=bytes.fromhex(''.join(l.split(':',1)[1].split('  ',1)[0].strip().replace(' ','') for l in st['extradata'].strip().splitlines()));need(conf==c and int(st['extradata_size'])==len(c),'configuration wrap')
                q,=probe['packets'];at,size=int(q['pos']),int(q['size']);need('K'in q['flags'] and int(q['pts'])==0 and path.read_bytes()[at:at+size]==p,'FFprobe key packet')
                ref=run([ff,'-v','error','-xerror','-err_detect','explode','-i',path,'-frames:v',1,'-pix_fmt','yuv420p','-c:v','rawvideo','-threads',1,'-f','rawvideo','pipe:1'])
                got=run([fm,'ffv1-v3-single-decode41',w,h],pack(c,p))
                need(raw==ref==got,'native E, independent FFmpeg D and native D lossless mismatch')
                cases.append(dict(w=w,h=h,pattern=pattern,samples=n,packet_bytes=len(p),raw_sha=sha(raw),packet_sha=sha(p)))
            bad=bytearray(c);bad[-1]^=1
            for name,b in [('config-crc',pack(bad,raw)),('config-empty',pack(b'',raw)),('config-trailing',pack(c+b'\0',raw)),('short-raw',pack(c,raw[:-1])),('extra-raw',pack(c,raw+b'\0'))]:
                run(cmd,b,False);neg.append((w,h,name))
        run([fm,'ffv1-v3-single-config42'],b'x',False);neg.append('configuration-fixture-unexpected-input')
        run([fm,'ffv1-v3-single-encode42',2048,1024],pack(c,raw),False);neg.append('geometry-cap')
    print(json.dumps(dict(profile='FFV1 v3 single-slice range-default keyframe encoder YUV420p8 CRC, exact canonical extradata negotiated',hashes=hashes,config_sha=sha(c),cases=cases,rejected=neg,samples=sum(x['samples'] for x in cases)),indent=2))
if __name__=='__main__':main()
