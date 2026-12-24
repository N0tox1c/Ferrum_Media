#!/usr/bin/env python3
"""AV1 hierarchical temporal-unit encoder: hidden refs, show-existing, closed-GOP and true FFmpeg 9.1/libdav1d read."""
import argparse,json,math,struct,sys
sys.dont_write_bytecode=True
from pathlib import Path
from check_av1_hierarchical30 import need, sha, run, unpack, inspect, ivf
def frame(w,h,t):
    # Nonzero low-order bits detect accidental 8-bit input truncation.
    return b''.join(struct.pack('<H',lo+((x*dx+y*dy+9*t+(65 if (x-t)%17<3 else 0))%span))
                    for pw,ph,lo,span,dx,dy in [(w,h,64,801,9,13),(w//2,h//2,64,833,17,5),(w//2,h//2,64,835,5,21)]
                    for y in range(ph) for x in range(pw))
def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ['candidate','ffmpeg','ffprobe']:
        parser.add_argument('--'+name,required=True,type=Path);parser.add_argument('--'+name+'-sha',required=True)
    parser.add_argument('--fixture-generator',type=Path)
    a=parser.parse_args();fm,ff,fp=[getattr(a,x).resolve(strict=True) for x in ('candidate','ffmpeg','ffprobe')]
    hashes={n:sha(p.read_bytes()) for n,p in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]}
    for n in ('candidate','ffmpeg','ffprobe'):need(hashes[n]==getattr(a,n+'_sha'),'binary hash mismatch: '+n)
    for p in (ff,fp):need(run([p,'-version']).splitlines()[0].startswith((p.name+' version 9.1 ').encode()),'wrong oracle')
    cases=[];neg=[]
    for w,h,n in [(32,32,1),(64,48,9),(96,64,17),(160,128,12),(32,32,32)]:
        raw=b''.join(frame(w,h,i)for i in range(n))
        packed=run([fm,'av1-hierarchical10-encode33',w,h,n],raw);packets=unpack(packed,n);stats=[inspect(x) for x in packets]
        keys=[i for i,(k,_,_) in enumerate(stats)if k];hidden=sum(x[1] for x in stats);existing=sum(x[2] for x in stats)
        need(keys==list(range(0,n,8)),'GOP key locations')
        if n>8:need(hidden>0 and existing>0,'hierarchical must emit hidden references and show-existing')
        data=ivf(w,h,packets)
        probe=json.loads(run([fp,'-v','error','-f','ivf','-show_packets','-show_frames','-show_streams','-show_entries','packet=pts,flags:frame=pts,key_frame,width,height:stream=codec_name,profile,width,height,pix_fmt,color_range','-of','json','-i','pipe:0'],data))
        stream=probe['streams'][0]
        need((stream['codec_name'],stream['profile'],stream['width'],stream['height'],stream['pix_fmt'],stream['color_range'])==('av1','Main',w,h,'yuv420p10le','tv'),'oracle stream format')
        # ffprobe emits interleaved packets_and_frames when both requested.
        records=probe.get('packets_and_frames',[]);p=[r for r in records if r['type']=='packet'];f=[r for r in records if r['type']=='frame']
        if not records:p=probe['packets'];f=probe['frames']
        need([int(x['pts']) for x in p]==list(range(n)) and [i for i,x in enumerate(p)if 'K'in x['flags']]==keys,'oracle packet timing/key')
        need(len(f)==n and [int(x['pts']) for x in f]==list(range(n)) and [i for i,x in enumerate(f)if x['key_frame']]==keys,'oracle display timing/key/count')
        decode=lambda buf:run([ff,'-v','error','-xerror','-c:v','libdav1d','-threads','1','-f','ivf','-i','pipe:0','-fps_mode','passthrough','-pix_fmt','yuv420p10le','-f','rawvideo','pipe:1'],buf)
        dec=decode(data);need(len(dec)==len(raw),'decoded frame extent')
        e=[abs(x[0]-y[0]) for x,y in zip(struct.iter_unpack("<H",raw),struct.iter_unpack("<H",dec))];peak=max(e);rms=math.sqrt(sum(x*x for x in e)/len(e));need(peak<=200 and rms<=32,f'quality limit {peak}/{rms}')
        for start in keys[1:]:
            need(decode(ivf(w,h,packets[start:]))==dec[start*w*h*3:],'closed GOP decode restart mismatch')
        cases.append(dict(w=w,h=h,n=n,keys=len(keys),hidden=hidden,show_existing=existing,closed_restarts=len(keys)-1,plane_bytes=len(dec),peak=peak,rms=rms,decoded_sha=sha(dec),ivf_sha=sha(data)))
    for name,w,h,n,data in [('sample-out-of-range',32,32,1,b'\x00\x04'+bytes(3070)),('short',32,32,2,bytes(1536)),('odd',31,32,1,bytes(31*32*2+16*16*4)),('excess',32,32,33,bytes(3072*33)),('zero',32,32,0,b''),('geometry',162,128,1,bytes(162*128*3))]:
        run([fm,'av1-hierarchical10-encode33',w,h,n],data,False);neg.append(name)
    print(json.dumps(dict(profile='AV1 Main 10-bit I420 hierarchical GOP8 fixed 25fps, hidden refs/show-existing per bounded temporal unit',hashes=hashes,cases=cases,rejected=neg,frames=sum(x['n'] for x in cases),hidden=sum(x['hidden'] for x in cases),show_existing=sum(x['show_existing'] for x in cases),plane_bytes=sum(x['plane_bytes'] for x in cases)),indent=2))
if __name__=='__main__':main()
