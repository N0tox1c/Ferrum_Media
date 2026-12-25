#!/usr/bin/env python3
"""FFV1 v3 single-slice RGBA CRC encoder differential crossread; AVI wrapping fixture only."""
from pathlib import Path
import argparse,hashlib,json,random,tempfile,struct,sys
sys.dont_write_bytecode=True
from check_ffv1_v3_41 import sha,need,run,pack,crc,repaired
from check_ffv1_11 import chunk
def avi(c,p,w,h):
    avih=struct.pack('<14I',40000,0,0,0,1,0,1,len(p),w,h,0,0,0,0)
    strh=struct.pack('<4s4sIHHIIIIIIIIhhhh',b'vids',b'FFV1',0,0,0,0,1,25,0,1,len(p),0xffffffff,0,0,0,w,h)
    strf=struct.pack('<IiiHH4sIiiII',40+len(c),w,h,1,24,b'FFV1',w*h*3,0,0,0,0)+c
    hdrl=chunk(b'LIST',b'hdrl'+chunk(b'avih',avih)+chunk(b'LIST',b'strl'+chunk(b'strh',strh)+chunk(b'strf',strf)))
    return chunk(b'RIFF',b'AVI '+hdrl+chunk(b'LIST',b'movi'+chunk(b'00dc',p)))
def cfg_pkt(ff,fp,path,w,h,raw,*,coder='range_def',crc=1,slices=4,frames=1,g=1):
    run([ff,'-v','error','-y','-f','rawvideo','-pix_fmt','rgba','-s',f'{w}x{h}','-r',25,'-i','pipe:0','-frames:v',frames,'-c:v','ffv1','-pix_fmt','bgra','-level',3,'-coder',coder,'-slicecrc',crc,'-slices',slices,'-g',g,'-threads',1,path],raw)
    probe=json.loads(run([fp,'-v','error','-show_entries','stream=codec_name,width,height,pix_fmt,extradata,extradata_size:packet=pts,flags,pos,size','-show_data','-of','json',path]))
    st,=probe['streams'];need((st['codec_name'],st['width'],st['height'],st['pix_fmt'])==('ffv1',w,h,'bgra'),'reference descriptor')
    config=bytes.fromhex(''.join(l.split(':',1)[1].split('  ',1)[0].strip().replace(' ','') for l in st['extradata'].strip().splitlines()));need(len(config)==int(st['extradata_size']),'configuration extent')
    f=path.read_bytes();ps=[]
    for p in probe['packets']:
        at,size=int(p['pos']),int(p['size']);need(at>=0 and 0<size<=len(f)-at,'packet bounds');ps.append((p['flags'],f[at:at+size]))
    return config,ps
def split_grid(p):
    pos=len(p);rev=[]
    for _ in range(4):
        need(pos>=9,'slice footer');n=int.from_bytes(p[pos-8:pos-5],'big');start=pos-8-n
        need(n>=1 and start>=0 and p[pos-5]==0 and crc(p[start:pos])==0,'slice CRC footer')
        rev.append(p[start:pos]);pos=start
    need(pos==0,'exact four-slice packet extent')
    return list(reversed(rev))
def main():
    a=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        a.add_argument('--'+n,required=True,type=Path);a.add_argument('--'+n+'-sha',required=True)
    a=a.parse_args();fm,ff,fp=[getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')]
    hashes={n:sha(p.read_bytes()) for n,p in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]}
    for n,v in hashes.items():need(v==getattr(a,n+'_sha'),'binary pin')
    for p in (ff,fp):need(run([p,'-version']).splitlines()[0].startswith((p.name+' version 9.1 ').encode()),'wrong oracle')
    c=run([fm,'ffv1-v3-grid2-config47','rgba'],bytes([0]));need(4<=len(c)<=1024 and crc(c)==0,'generated config CRC/extent')
    need(run([fm,'ffv1-v3-grid2-config47','rgba'],bytes([0]))==c,'stable config')
    cases=[];neg=[]
    with tempfile.TemporaryDirectory(prefix='ffv1-v3-42-') as td:
        path=Path(td)/'native.avi'
        for w,h in [(16,16),(36,28),(64,48),(132,100),(256,144)]:
            n=w*h*4;rng=random.Random(9383+w)
            for pattern,raw in [('mixed',bytes(([255, 0, 1, 0, 1, 2, 255, 255, 127, 128, 255, 1, 255, 255, 255, 128][i] if i<16 else ((17+i*31+i//w*7)%256 if i%7 else rng.randrange(256))) for i in range(n))),('flat',bytes([0])*n)]:
                cmd=[fm,'ffv1-v3-grid2-encode47','rgba',w,h];p=run(cmd,pack(c,raw))
                need(36<=len(p)<=4*1024*1024,'packet extent');split_grid(p)
                path.write_bytes(avi(c,p,w,h));probe=json.loads(run([fp,'-v','error','-show_entries','stream=codec_name,width,height,pix_fmt,extradata,extradata_size:packet=pts,flags,pos,size','-show_data','-of','json',path]))
                st,=probe['streams'];need((st['codec_name'],st['width'],st['height'],st['pix_fmt'])==('ffv1',w,h,'bgra'),'FFprobe descriptor')
                conf=bytes.fromhex(''.join(l.split(':',1)[1].split('  ',1)[0].strip().replace(' ','') for l in st['extradata'].strip().splitlines()));need(conf==c and int(st['extradata_size'])==len(c),'configuration wrap')
                q,=probe['packets'];at,size=int(q['pos']),int(q['size']);need('K'in q['flags'] and int(q['pts'])==0 and path.read_bytes()[at:at+size]==p,'FFprobe key packet')
                ref=run([ff,'-v','error','-xerror','-err_detect','explode','-i',path,'-frames:v',1,'-pix_fmt','rgba','-c:v','rawvideo','-threads',1,'-f','rawvideo','pipe:1'])
                got=run([fm,'ffv1-v3-grid2-decode47','rgba',w,h],pack(c,p))
                need(raw==ref==got,'native E, independent FFmpeg D and native D lossless mismatch')
                ext,ps=cfg_pkt(ff,fp,path,w,h,raw);(flags,pref),=ps;need('K' in flags,'external key')
                need(run([fm,'ffv1-v3-grid2-decode47','rgba',w,h],pack(ext,pref))==raw,'independently generated external D mismatch')
                cases.append(dict(w=w,h=h,pattern=pattern,external_config_sha=sha(ext),external_packet_sha=sha(pref),samples=len(raw),packet_bytes=len(p),raw_sha=sha(raw),packet_sha=sha(p)))
            bad=bytearray(c);bad[-1]^=1
            for name,b in [('config-crc',pack(bad,raw)),('config-empty',pack(b'',raw)),('config-trailing',pack(c+b'\0',raw)),('short-raw',pack(c,raw[:-1])),('extra-raw',pack(c,raw+b'\0'))]:
                run(cmd,b,False);neg.append((w,h,name))
            dec=[fm,'ffv1-v3-grid2-decode47','rgba',w,h];q=bytearray(pref);q[-1]^=1
            slices=split_grid(pref);err=bytearray(slices[-1][:-4]);err[-1]=1
            for name,b in [('packet-crc',pack(ext,q)),('truncate',pack(ext,pref[:-1])),('invalid-status',pack(ext,b''.join(slices[:-1])+repaired(bytes(err)))),('duplicate-slice',pack(ext,b''.join(slices[:3]+[slices[2]]))),('reordered-slices',pack(ext,b''.join([slices[0],slices[2],slices[1],slices[3]]))),('missing-slice',pack(ext,b''.join(slices[:3])))]:
                run(dec,b,False);neg.append((w,h,name))
            run([fm,'ffv1-v3-single-decode41',w,h],pack(ext,pref),False);neg.append((w,h,'single-slice profile mismatch'))
            run([fm,'ffv1-v3-grid2-decode47','rgb24',w,h],pack(ext,pref),False);neg.append((w,h,'alpha profile mismatch'))
        run([fm,'ffv1-v3-grid2-config47','rgba'],b'x',False);neg.append('configuration-fixture-unexpected-input')
        run([fm,'ffv1-v3-grid2-encode47','rgba',2048,1024],pack(c,raw),False);neg.append('geometry-cap');run([fm,'ffv1-v3-grid2-decode47','rgba',w-2,h],pack(ext,pref),False);neg.append('unaligned-luma-chroma-boundary')
    print(json.dumps(dict(profile='FFV1 v3 2x2 slice range-default keyframe RGBA D/E CRC, exact canonical encode extradata negotiated',hashes=hashes,config_sha=sha(c),cases=cases,rejected=neg,samples=sum(x['samples'] for x in cases)),indent=2))
if __name__=='__main__':main()
