#!/usr/bin/env python3
"""Native MPEG4 Part2 and baseline H263 parser byte-exact packet boundaries."""
import argparse, json, struct, subprocess
from pathlib import Path
from check_mpeg_residual21 import run,sha

def candidate_records(buf,codec):
    out=[]
    while buf:
        if codec=='mpeg4':
            if len(buf)<25:raise ValueError('truncated candidate record')
            off,n,kind,key,coded,w,h,res,base,increment=struct.unpack_from('>QIBBBHHHHH',buf)
            if not coded or kind>2 or key!=int(kind==0) or not 0<=increment<res:raise ValueError('invalid VOP metadata')
            k='IPB'[kind];prefix=25
            metadata=dict(vop_time_increment_resolution=res,modulo_time_base=base,vop_time_increment=increment)
        else:
            if len(buf)<20:raise ValueError('truncated H263 record')
            off,n,intra,key,tr,quant,w,h=struct.unpack_from('>QIBBBBHH',buf)
            if intra not in (0,1) or key!=intra or not 1<=quant<=31:raise ValueError('invalid H263 metadata')
            k='I' if intra else 'P';prefix=20
            metadata=dict(temporal_reference=tr,quantizer=quant)
        payload=buf[prefix:prefix+n]
        if len(payload)!=n:raise ValueError('truncated AU payload')
        out.append(dict(offset=off,length=n,picture_type=k,key=key,width=w,height=h,payload=payload,**metadata))
        buf=buf[prefix+n:]
    return out

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('ffmpeg','ffprobe','fixture-generator','candidate'):
        p.add_argument('--'+n,type=Path,required=True)
        p.add_argument('--'+n+'-sha',required=True)
    a=p.parse_args()
    f,probe,g,c=[i.resolve() for i in (a.ffmpeg,a.ffprobe,a.fixture_generator,a.candidate)]
    for v,h in ((f,a.ffmpeg_sha),(probe,a.ffprobe_sha),(g,a.fixture_generator_sha),(c,a.candidate_sha)):
        if sha(v.read_bytes())!=h:raise ValueError('binary hash mismatch')
    if not run([f,'-version']).startswith(b'ffmpeg version 9.1 ') or not run([probe,'-version']).startswith(b'ffprobe version 9.1 '):raise ValueError('reference version')
    cases=[];rejected=[];streams={}
    clips=[('mpeg4',64,48,'25',0,4,8),('mpeg4',96,64,'30000/1001',2,5,11),('mpeg4',128,80,'15',1,3,7),
           ('h263',128,96,'25',0,4,7),('h263',176,144,'15',0,3,8),('h263',352,288,'30000/1001',0,4,6)]
    for codec,w,h,rate,bframes,gop,n in clips:
        fmt='m4v' if codec=='mpeg4' else 'h263'
        data=run([g,'-v','error','-f','lavfi','-i',f'testsrc2=s={w}x{h}:r={rate}','-frames:v',n,
                  '-threads','1','-c:v',codec,'-bf',bframes,'-g',gop,'-q:v','5','-f',fmt,'pipe:1'])
        streams.setdefault(codec,[]).append(data)
        oracle=json.loads(run([probe,'-v','error','-f',fmt,'-show_packets','-show_frames','-show_entries',
              'packet=pos,size,flags:frame=pkt_pos,key_frame,pict_type,width,height','-of','json','-i','pipe:0'],data))['packets_and_frames']
        packets=[(int(x['pos']),int(x['size'])) for x in oracle if x['type']=='packet']
        frames={int(x['pkt_pos']):x for x in oracle if x['type']=='frame'}
        assert len(packets)==len(frames)==n
        got=None
        for chunk in (1,2,7,17,4096):
            buf=run([c,codec+'-parse',chunk],data)
            if got is None:got=buf
            elif got!=buf:raise ValueError('chunk-dependent framing')
        records=candidate_records(got,codec)
        if [(r['offset'],r['length']) for r in records]!=packets:raise ValueError((codec,'boundary mismatch'))
        if b''.join(r['payload'] for r in records)!=data:raise ValueError('packet material changed')
        for r in records:
            fr=frames[r['offset']]
            if (r['picture_type'],r['key'],r['width'],r['height'])!=(fr['pict_type'],fr['key_frame'],fr['width'],fr['height']):
                raise ValueError((codec,'picture metadata mismatch',r['offset'],fr))
        if bframes and not any(r['picture_type']=='B' for r in records):raise ValueError('expected B-picture')
        cases.append(dict(codec=codec,width=w,height=h,rate=rate,bframes=bframes,frames=n,
                          kinds=''.join(r['picture_type'] for r in records),chunks=[1,2,7,17,4096],
                          coded_sha256=sha(data),candidate_records_sha256=sha(got),
                          positions=packets,oracle_picture_types=[frames[o]['pict_type'] for o,_ in packets]))
    for codec,seqs in streams.items():
        a0=seqs[0]
        if codec=='mpeg4':
            pos=a0.index(b'\0\0\1\xb6')
            v=bytearray(a0);v[pos+4]|=0xc0  # S VOP unsupported
            bad=[('initial-garbage',b'\xff'+a0),('truncated-vop',a0[:pos+4]),('only-vop-no-vol',a0[pos:]),('unsupported-s-vop',bytes(v)),('changed-vol',a0+seqs[1])]
        else:
            v=bytearray(a0);v[3]^=2
            q=bytearray(a0);q[5]&=0xe0
            bad=[('initial-garbage',b'\xff'+a0),('truncated-header',a0[:4]),('bad-marker',bytes(v)),('zero-quantizer',bytes(q)),('changed-geometry',a0+seqs[1])]
        for kind,data in bad:
            r=subprocess.run([str(c),codec+'-parse','7'],input=data,capture_output=True,timeout=60)
            if r.returncode==0 or r.stdout:raise ValueError((codec,'accepted invalid fixture',kind))
            rejected.append(codec+':'+kind)
    print(json.dumps(dict(result='PASS',passed=len(cases),cases=cases,rejected=rejected,ffmpeg_sha256=a.ffmpeg_sha,
                          ffprobe_sha256=a.ffprobe_sha,fixture_generator_sha256=a.fixture_generator_sha,candidate_sha256=a.candidate_sha),indent=2))
if __name__=='__main__':main()
