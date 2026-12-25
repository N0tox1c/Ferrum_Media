#!/usr/bin/env python3
"""Qualify independent x264 normal DPB4 reference-B pyramid and paired short-term MMCO1 marking."""
import argparse,json,re,struct,tempfile
from pathlib import Path
from check_h264_sequence11 import require,sha,run,sample,Bits

def pack(records):
    return b''.join(struct.pack('>qqBI',pts,dts,key,len(au))+au for pts,dts,key,au in records)

def main(max_b=2):
    require(max_b in (2,4), "unqualified reorder limit")
    cmd="h264-bpyramid-normal74"
    p=argparse.ArgumentParser(description=__doc__)
    names=('candidate','ffmpeg','ffprobe','producer')
    for n in names:
        p.add_argument('--'+n,type=Path,required=True)
        p.add_argument('--'+n+'-sha',required=True)
    a=p.parse_args()
    bins={n:getattr(a,n).resolve(strict=True) for n in names}
    pins={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n in names:require(pins[n]==getattr(a,n+'_sha'),'binary SHA mismatch: '+n)
    for n in ('ffmpeg','ffprobe'):require(run([bins[n],'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference')
    fm,ff,fp,gen=bins.values()
    cases=[];negative=0
    with tempfile.TemporaryDirectory() as td:
        mp4=Path(td)/'sample.mp4';rawpath=Path(td)/'sample.h264'
        for profile,num in [('main',77),('high',100)]:
            for w,h,count,keyint in [(96,64,18,8),(160,96,31,16),(162,98,15,8),(320,240,15,8)]:
                raw=b''.join(sample(w,h,i) for i in range(count))
                direct='temporal' if max_b==4 and w in (96,162) else 'spatial'
                def encode(bframes,weightb=0,pyramid='normal'):
                    settings=f'direct={direct}:cabac=1:ref=1:bframes={bframes}:b-adapt=0:b-pyramid={pyramid}:weightp=0:weightb={weightb}:keyint={keyint}:min-keyint={keyint}:scenecut=0:slices=1:aud=0:repeat-headers=1'
                    run([gen,'-v','error','-y','-f','rawvideo','-pix_fmt','yuv420p','-s',f'{w}x{h}','-r','25','-i','pipe:','-c:v','libx264','-threads','1','-profile:v',profile,'-level','3.1','-x264-params',settings,'-video_track_timescale','25',mp4],raw)
                    probe=json.loads(run([fp,'-v','error','-select_streams','v','-show_packets','-show_streams','-of','json',mp4]))
                    packets=probe['packets'];s=probe['streams'][0]
                    require(len(packets)==count and s['time_base']=='1/25','source MP4 clock/count')
                    require((s['profile'],s['width'],s['height'],s['pix_fmt'])==(profile.title(),w,h,'yuv420p'),'source profile mismatch')
                    # Strip only user-data SEI from elementary oracle copy. VCL
                    # and parameter NALs remain identical to container packets.
                    coded=run([ff,'-v','error','-i',mp4,'-map','0:v','-c','copy','-bsf:v','h264_mp4toannexb,filter_units=remove_types=6','-f','h264','pipe:'])
                    rawpath.write_bytes(coded)
                    ps=json.loads(run([fp,'-v','error','-f','h264','-show_packets','-of','json',rawpath]))['packets']
                    require(len(ps)==count,'Annex-B packet count')
                    aus=[coded[int(x['pos']):int(x['pos'])+int(x['size'])] for x in ps]
                    require(b''.join(aus)==coded,'incomplete Annex-B packets')
                    records=[(int(x['pts'])-3,int(x['dts'])-3,int('K'in x['flags']),au) for x,au in zip(packets,aus)]
                    require(all(int(x['duration'])==1 for x in packets),'non-unit duration')
                    return records,coded
                bframes=3 if max_b==4 and w==160 else max_b
                records,coded=encode(bframes)
                pts=[x[0] for x in records]
                require(any(y<x for x,y in zip(pts,pts[1:])) and sorted(pts)==list(range(-3,count-3)),'no actual nonmonotone presentation timing')
                frames=json.loads(run([fp,'-v','error','-select_streams','v','-show_frames','-show_entries','frame=pict_type,pts','-of','json',mp4]))['frames']
                bcount=sum(x['pict_type']=='B' for x in frames)
                require(len(frames)==count and bcount>0 and 'B'*bframes in ''.join(x['pict_type'] for x in frames),'reference source lacks consecutive B pictures')
                # Independently inspect direct_spatial_mv_pred_flag in each B slice;
                # a producer setting alone does not demonstrate temporal-direct input.
                flags=[]; reference_b=0;ref_mmco=0;mmco_p=0;reordered_p=0;dpb_caps=[]
                for nal in re.split(b'\x00{2,3}\x01',coded)[1:]:
                    b=Bits(nal[1:])
                    if nal[0]&31==7:
                        pid=b.read(8);b.read(16);b.ue()
                        if pid==100:
                            require(b.ue()==1 and b.ue()==0 and b.ue()==0 and b.read(2)==0,'unexpected high-profile SPS')
                        fb=b.ue()+4;require(b.ue()==0,'unexpected POC mode');pb=b.ue()+4;dpb_caps.append(b.ue())
                    if nal[0]&31==1:
                        b.ue();ty=b.ue()%5;b.ue();b.read(fb);b.read(pb)
                        if ty==1:flags.append(b.read(1))
                        if ty==1 and nal[0]&0x60:reference_b+=1
                        if ty in (0,1):
                            if b.read(1):
                                require(b.ue()==0 and (ty!=1 or b.ue()==0),'unexpected active L0/L1')
                            if b.read(1):
                                require(ty==0 and b.ue()==0 and b.ue()==1 and b.ue()==3,'unexpected L0 list modification');reordered_p+=1
                            if ty==1:require(b.read(1)==0,'unexpected L1 list modification')
                            if nal[0]&0x60 and b.read(1):
                                if ty==1:
                                    require(b.ue()==1 and b.ue() in (3,4) and b.ue()==1 and b.ue()==1 and b.ue()==0,'unexpected normal pyramid paired MMCO1')
                                else:require(b.ue()==1 and b.ue()==3 and b.ue()==0,'unexpected normal pyramid terminal P MMCO1')
                                if ty==1:ref_mmco+=1
                                else:mmco_p+=1
                require(reference_b>0 and ref_mmco>0 and reordered_p>0 and set(dpb_caps)=={4},'missing actual normal DPB4 pyramid / paired MMCO1')
                require(len(flags)==bcount and set(flags)=={int(direct=='spatial')},'B direct syntax mismatch')
                ref=run([ff,'-v','error','-xerror','-threads','1','-i',mp4,'-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:'])
                got=run([fm,cmd,w,h,num,count],pack(records))
                extent=w*h*3//2
                require(len(got)==count*(8+extent),'output record extent')
                display=[(struct.unpack('>q',got[i:i+8])[0],got[i+8:i+8+extent]) for i in range(0,len(got),8+extent)]
                require([p for p,_ in display]==list(range(-3,count-3)),'presentation PTS order mismatch')
                require(b''.join(x for _,x in display)==ref,'B-frame reconstructed planes mismatch')
                cases.append(dict(profile=profile,b_run=bframes,direct=direct,width=w,height=h,frames=count,b_frames=bcount,keyint=keyint,reference_b=reference_b,ref_mmco=ref_mmco,mmco_p=mmco_p,reordered_p=reordered_p,paired_mmco1_operations=2*ref_mmco,decode_order_pts=pts,output_pts=[p for p,_ in display],bitstream_sha=sha(coded),planes_sha=sha(ref)))
                # Missing B (finish gap), bad DTS, PTS disagreement, missing initial IDR.
                q=list(records);pt,dt,key,au=q[2]
                for bad in [q[:2],q[:3],q[:2]+[(pt,dt,1-key,au)]+q[3:],q[:2]+[(pt,dt+1,key,au)]+q[3:],q[:2]+[(pt+1,dt,key,au)]+q[3:],q[1:]]:
                    run([fm,cmd,w,h,num,len(bad)],pack(bad),False);negative+=1
                if True:
                    run([fm,'h264-bpyramid-strict70',w,h,num,count],pack(records),False);negative+=1
                for other in [encode(3)[0],encode(2,1)[0],encode(2,0,'none')[0],encode(2,0,'strict')[0]]:
                    run([fm,cmd,w,h,num,len(other)],pack(other),False);negative+=1
    print(json.dumps(dict(profile='h264-main-high-closed-normal-bpyramid2-dpb4',binary_sha256=pins,positive_cases=cases,negative_cases=negative),indent=2))
if __name__=='__main__':main()
