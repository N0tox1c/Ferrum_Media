#!/usr/bin/env python3
"""True high-depth AV1 GOP16 hidden references/show-existing, up to 64 frames, exact independent decoder and closed GOPs."""
import argparse,json,math,struct
from pathlib import Path
from check_av1_hierarchical30 import need,sha,run,unpack,ivf,inspect as inspect10
from check_av1_hierarchical10_33 import frame as frame10
from check_av1_hierarchical42012_39 import frame as frame42012, inspect as inspect12
from check_av1_hierarchical44412_39 import frame as frame44412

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
    for fmt,pix,profile,depth,frame,inspect,old_dec,old_enc,mult in [
        ('42010','yuv420p10le','Main',10,frame10,inspect10,'av1-hierarchical10-decode34','av1-hierarchical10-encode33',3),
        ('42012','yuv420p12le','Professional',12,frame42012,inspect12,'av1-hierarchical42012-decode39','av1-hierarchical42012-encode39',3),
        ('44412','yuv444p12le','Professional',12,frame44412,inspect12,'av1-hierarchical44412-decode39','av1-hierarchical44412-encode39',6),
    ]:
        for w,h,n in [(32,32,17),(64,48,33),(32,32,64)]:
            raw=b''.join(frame(w,h,i)for i in range(n))
            packed=run([fm,'av1-hierarchical-gop16-encode83',fmt,w,h,n],raw)
            packets=unpack(packed,n);stats=[inspect(x) for x in packets]
            keys=[i for i,(k,_,_) in enumerate(stats)if k];hidden=sum(x[1] for x in stats);existing=sum(x[2] for x in stats)
            need(keys==list(range(0,n,16)),'GOP16 key positions')
            need(hidden>0 and existing>0 and any(x[1]>0 for x in stats[8:16]) and any(x[2]>0 for x in stats[8:16]),'inter frames beyond old GOP8 must use actual hidden/show-existing')
            data=ivf(w,h,packets)
            probe=json.loads(run([fp,'-v','error','-f','ivf','-show_packets','-show_frames','-show_streams','-show_entries','packet=pts,flags:frame=pts,key_frame,width,height:stream=codec_name,profile,width,height,pix_fmt,color_range','-of','json','-i','pipe:0'],data))
            s=probe['streams'][0]
            need((s['codec_name'],s['profile'],s['width'],s['height'],s['pix_fmt'],s['color_range'])==('av1',profile,w,h,pix,'tv'),'oracle profile/format')
            rr=probe.get('packets_and_frames',[]);pp=[r for r in rr if r['type']=='packet'];ffr=[r for r in rr if r['type']=='frame']
            if not rr:pp=probe['packets'];ffr=probe['frames']
            need([int(x['pts']) for x in pp]==list(range(n)) and [i for i,x in enumerate(pp)if 'K'in x['flags']]==keys,'packet clock/key')
            need([int(x['pts']) for x in ffr]==list(range(n)) and [i for i,x in enumerate(ffr)if x['key_frame']]==keys,'display clock/key')
            def decode(g):return run([ff,'-v','error','-xerror','-c:v','libdav1d','-threads','1','-f','ivf','-i','pipe:0','-fps_mode','passthrough','-pix_fmt',pix,'-f','rawvideo','pipe:1'],ivf(w,h,g))
            ref=decode(packets);need(len(ref)==len(raw),'oracle output extent')
            got=run([fm,'av1-hierarchical-gop16-decode83',fmt,w,h,n],packed);need(got==ref,'native exact samples')
            low=sum((v & ((1<<(depth-8))-1))!=0 for v, in struct.iter_unpack('<H',ref));need(low>0,'no actual low-order bits')
            e=[abs(x[0]-y[0]) for x,y in zip(struct.iter_unpack('<H',raw),struct.iter_unpack('<H',ref))]
            peak=max(e);rms=math.sqrt(sum(v*v for v in e)/len(e));scale=1<<(depth-10)
            need(peak<=200*scale and rms<=32*scale,f'quality limit {fmt} {peak}/{rms}')
            ext=w*h*mult
            for i in keys:
                group=packets[i:i+16]
                gs=run([fm,'av1-hierarchical-gop16-decode83',fmt,w,h,len(group)],b''.join(map(rec,group)))
                need(gs==decode(group)==ref[i*ext:(i+len(group))*ext],'standalone closed GOP mismatch')
            # Old GOP8 profile must reject a GOP16 stream at the first no-key boundary.
            run([fm,old_dec,w,h,9],b''.join(map(rec,packets[:9])),False);neg.append(fmt+'-old-gop8')
            run([fm,'av1-hierarchical-gop16-decode83',fmt,w,h,n],packed[:-1],False);neg.append(fmt+'-truncated')
            cases.append(dict(format=fmt,w=w,h=h,n=n,key_packets=keys,hidden=hidden,show_existing=existing,standalone_gops=len(keys),low_bits=low,peak=peak,rms=rms,decoded_sha=sha(ref),ivf_sha=sha(data)))
        # Old GOP8 source cannot silently fall back in selected GOP16 decoder.
        short8=run([fm,old_enc,32,32,9],b''.join(frame(32,32,i)for i in range(9)))
        run([fm,'av1-hierarchical-gop16-decode83',fmt,32,32,9],short8,False);neg.append(fmt+'-unexpected-key')
        for label,w,h,n,raw in [('out-of-depth',32,32,1,struct.pack('<H',1<<depth)+bytes(32*32*mult-2)),('odd',31,32,1,bytes(31*32*mult)),('zero',32,32,0,b''),('over-count',32,32,65,bytes(32*32*mult*65)),('trailing',32,32,1,bytes(32*32*mult+1))]:
            run([fm,'av1-hierarchical-gop16-encode83',fmt,w,h,n],raw,False);neg.append(fmt+'-'+label)
        run([fm,'av1-hierarchical-gop16-decode83',fmt,32,32,65],packed,False);neg.append(fmt+'-decode-cap')
    print(json.dumps(dict(profile='AV1 native high-depth encode/decode closed GOP16 hierarchical temporal units',hashes=hashes,cases=cases,rejected=neg),indent=2))
if __name__=='__main__':main()
