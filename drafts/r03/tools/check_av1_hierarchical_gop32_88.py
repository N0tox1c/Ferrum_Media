#!/usr/bin/env python3
"""AV1 High/Professional 4:4:4 and Main/Professional grayscale GOP32 temporal units, genuine hierarchical references and exact crossread."""
import argparse,json,math,struct
from pathlib import Path
from check_av1_hierarchical30 import need,sha,run,unpack,ivf
from check_av1_hierarchical444_37 import frame as frame444,inspect as inspect444
from check_av1_hierarchical44412_39 import frame as frame44412,inspect as inspect44412
from check_av1_hierarchicalgray8_40 import frame as framegray8,inspect as inspectgray8
from check_av1_hierarchicalgray10_40 import frame as framegray10,inspect as inspectgray10
from check_av1_hierarchicalgray12_40 import frame as framegray12,inspect as inspectgray12

def rec(p):return struct.pack('>I',len(p))+p
def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
    a=p.parse_args();fm,ff,fp=[getattr(a,x).resolve(strict=True) for x in ('candidate','ffmpeg','ffprobe')]
    hashes={n:sha(b.read_bytes()) for n,b in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]}
    for n in ('candidate','ffmpeg','ffprobe'):need(hashes[n]==getattr(a,n+'_sha'),'binary hash mismatch '+n)
    for n,b in [('ffmpeg',ff),('ffprobe',fp)]:need(run([b,'-version']).splitlines()[0].startswith((n+' version 9.1 ').encode()),'wrong oracle')
    cases=[];neg=[]
    for fmt,pix,profile,depth,frame,inspect,ratio,peak_limit,rms_limit in [
        ('4448','yuv444p','High',8,frame444,inspect444,3,60,12),
        ('44412','yuv444p12le','Professional',12,frame44412,inspect44412,6,800,128),
        ('gray8','gray','Main',8,framegray8,inspectgray8,1,50,8),
        ('gray10','gray10le','Main',10,framegray10,inspectgray10,2,200,32),
        ('gray12','gray12le','Professional',12,framegray12,inspectgray12,2,800,128),
    ]:
        size32=int(32*32*ratio)
        geometries=([(160,128,33)] if fmt=="gray8" else [(96,64,33)] if fmt=="44412" else [])+[(48,32,33),(32,32,96)]
        for w,h,n in geometries:
            raw=b''.join(frame(w,h,i)for i in range(n))
            packed=run([fm,'av1-hierarchical-gop32-encode85',fmt,w,h,n],raw)
            packets=unpack(packed,n);stats=[inspect(x) for x in packets]
            keys=[i for i,(k,_,_) in enumerate(stats)if k];hidden=sum(x[1] for x in stats);existing=sum(x[2] for x in stats)
            need(keys==list(range(0,n,32)),'GOP32 key positions')
            need(hidden>0 and existing>0 and any(x[1]>0 for x in stats[16:32]) and any(x[2]>0 for x in stats[16:32]),'inter frames beyond old GOP16 must use actual hidden/show-existing')
            data=ivf(w,h,packets)
            probe=json.loads(run([fp,'-v','error','-f','ivf','-show_packets','-show_frames','-show_streams','-show_entries','packet=pts,flags:frame=pts,key_frame,width,height:stream=codec_name,profile,width,height,pix_fmt,color_range','-of','json','-i','pipe:0'],data))
            s=probe['streams'][0]
            need((s['codec_name'],s['profile'],s['width'],s['height'],s['pix_fmt'],s['color_range'])==('av1',profile,w,h,pix,'tv'),'oracle profile/format')
            rr=probe.get('packets_and_frames',[]);pp=[r for r in rr if r['type']=='packet'];ffr=[r for r in rr if r['type']=='frame']
            if not rr:pp=probe['packets'];ffr=probe['frames']
            need([int(x['pts']) for x in pp]==list(range(n)) and [i for i,x in enumerate(pp)if 'K'in x['flags']]==keys,'packet clock/key')
            need([int(x['pts']) for x in ffr]==list(range(n)) and [i for i,x in enumerate(ffr)if x['key_frame']]==keys,'display clock/key')
            def decode(g):return run([ff,'-v','error','-xerror','-c:v','libdav1d','-threads','1','-f','ivf','-i','pipe:0','-fps_mode','passthrough','-pix_fmt',pix,'-color_range','tv','-c:v','rawvideo','-threads','1','-f','rawvideo','pipe:1'],ivf(w,h,g))
            ref=decode(packets);need(len(ref)==len(raw),'oracle output extent')
            got=run([fm,'av1-hierarchical-gop32-decode85',fmt,w,h,n],packed);need(got==ref,'native exact samples')
            low=0
            if depth>8:
                low=sum((v & ((1<<(depth-8))-1))!=0 for v, in struct.iter_unpack('<H',ref));need(low>0,'no actual low-order bits')
                e=[abs(x[0]-y[0]) for x,y in zip(struct.iter_unpack('<H',raw),struct.iter_unpack('<H',ref))]
            else:e=[abs(x-y) for x,y in zip(raw,ref)]
            peak=max(e);rms=math.sqrt(sum(v*v for v in e)/len(e))
            need(peak<=peak_limit and rms<=rms_limit,f'quality limit {fmt} {peak}/{rms}')
            ext=int(w*h*ratio)
            for i in keys:
                group=packets[i:i+32]
                gs=run([fm,'av1-hierarchical-gop32-decode85',fmt,w,h,len(group)],b''.join(map(rec,group)))
                need(gs==decode(group)==ref[i*ext:(i+len(group))*ext],'standalone closed GOP mismatch')
            # Old GOP16 profile must reject a GOP32 stream at the first no-key boundary.
            run([fm,"av1-hierarchical-gop16-decode83",fmt,w,h,17],b''.join(map(rec,packets[:17])),False);neg.append(fmt+'-old-gop16')
            run([fm,'av1-hierarchical-gop32-decode85',fmt,w,h,n],packed[:-1],False);neg.append(fmt+'-truncated')
            cases.append(dict(format=fmt,w=w,h=h,n=n,key_packets=keys,hidden=hidden,show_existing=existing,standalone_gops=len(keys),low_bits=low,peak=peak,rms=rms,decoded_sha=sha(ref),ivf_sha=sha(data)))
        # Old GOP16 source cannot silently fall back in selected GOP32 decoder.
        short16=run([fm,"av1-hierarchical-gop16-encode83",fmt,32,32,17],b''.join(frame(32,32,i)for i in range(17)))
        run([fm,'av1-hierarchical-gop32-decode85',fmt,32,32,17],short16,False);neg.append(fmt+'-unexpected-key')
        bad=[('odd',31,32,1,bytes(int(31*32*ratio))),('zero',32,32,0,b''),('over-count',32,32,97,bytes(size32*97)),('trailing',32,32,1,bytes(size32+1)),('short',32,32,1,bytes(size32-1))]
        if depth>8:bad.append(('out-of-depth',32,32,1,struct.pack('<H',1<<depth)+bytes(size32-2)))
        for label,w,h,n,raw in bad:
            run([fm,'av1-hierarchical-gop32-encode85',fmt,w,h,n],raw,False);neg.append(fmt+'-'+label)
        run([fm,'av1-hierarchical-gop32-decode85',fmt,32,32,97],packed,False);neg.append(fmt+'-decode-cap')
        other='42010'
        run([fm,'av1-hierarchical-gop32-decode85',other,32,32,96],packed,False);neg.append(fmt+'-cross-format')
    print(json.dumps(dict(profile='AV1 native 4448/44412/gray8/gray10/gray12 encode/decode closed GOP32 temporal units',hashes=hashes,cases=cases,rejected=neg),indent=2))
if __name__=='__main__':main()
