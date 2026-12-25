#!/usr/bin/env python3
"""Qualify independent weighted x264 normal DPB4 reference-B pyramid + actual explicit P and implicit B prediction."""
import argparse,json,re,struct,tempfile
from pathlib import Path
from check_h264_sequence11 import require,sha,run,sample,Bits

def pack(records):
    return b''.join(struct.pack('>qqBI',pts,dts,key,len(au))+au for pts,dts,key,au in records)

def main(max_b=2):
    require(max_b in (2,4), "unqualified reorder limit")
    cmd="h264-bpyramid-weighted75"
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
                def fade_sample(i):
                    original=sample(w,h,i)
                    gain=60+(i%8)*20
                    chroma=original[w*h:]
                    if w==162:
                        chroma=bytes(max(16,min(240,v+(i%8)*8-24)) for v in chroma)
                    return bytes(max(16,min(235,(int(v)*gain)//128)) for v in original[:w*h])+chroma
                raw=b''.join(fade_sample(i) for i in range(count))
                direct='temporal' if w in (96,162) else 'spatial'
                def encode(bframes,weightb=1,pyramid='normal',weightp=1):
                    settings=f'direct={direct}:cabac=1:ref=1:bframes={bframes}:b-adapt=0:b-pyramid={pyramid}:weightp={weightp}:weightb={weightb}:keyint={keyint}:min-keyint={keyint}:scenecut=0:slices=1:aud=0:repeat-headers=1'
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
                flags=[]; reference_b=0;ref_mmco=0;mmco_p=0;reordered_p=0;dpb_caps=[];weighted_modes=[];p_explicit=0;p_chroma=0
                for nal in re.split(b'\x00{2,3}\x01',coded)[1:]:
                    b=Bits(nal[1:])
                    if nal[0]&31==7:
                        pid=b.read(8);b.read(16);b.ue()
                        if pid==100:
                            require(b.ue()==1 and b.ue()==0 and b.ue()==0 and b.read(2)==0,'unexpected high-profile SPS')
                        fb=b.ue()+4;require(b.ue()==0,'unexpected POC mode');pb=b.ue()+4;dpb_caps.append(b.ue())
                    if nal[0]&31==8:
                        b.ue();b.ue();b.read(2);require(b.ue()==0,'unexpected FMO');b.ue();b.ue()
                        require(b.read(1)==1,'missing explicit P weighting');weighted_modes.append(b.read(2))
                    if nal[0]&31==1:
                        b.ue();ty=b.ue()%5;b.ue();b.read(fb);b.read(pb)
                        if ty==1:
                            flag=b.read(1);flags.append(flag)
                            require(flag==int(direct=='spatial' or not (nal[0]&96)),'normal pyramid direct flag differs from qualified reference/leaf mode')
                        if ty==1 and nal[0]&0x60:reference_b+=1
                        if ty in (0,1):
                            if b.read(1):
                                require(b.ue()==0 and (ty!=1 or b.ue()==0),'unexpected active L0/L1')
                            if b.read(1):
                                require(ty==0 and b.ue()==0 and b.ue()==1 and b.ue()==3,'unexpected L0 list modification');reordered_p+=1
                            if ty==1:require(b.read(1)==0,'unexpected L1 list modification')
                            if ty==0:
                                ld,cd=b.ue(),b.ue();require(ld<=7 and cd<=7,'P weight denom')
                                if b.read(1):
                                    weight,offset=b.se(),b.se()
                                    p_explicit+=int(weight!=(1<<ld) or offset!=0)
                                if b.read(1):
                                    for _ in range(2):
                                        weight,offset=b.se(),b.se()
                                        p_chroma+=int(weight!=(1<<cd) or offset!=0)
                            if nal[0]&0x60 and b.read(1):
                                if ty==1:
                                    require(b.ue()==1 and b.ue() in (3,4) and b.ue()==1 and b.ue()==1 and b.ue()==0,'unexpected normal pyramid paired MMCO1')
                                else:require(b.ue()==1 and b.ue()==3 and b.ue()==0,'unexpected normal pyramid terminal P MMCO1')
                                if ty==1:ref_mmco+=1
                                else:mmco_p+=1
                require(set(weighted_modes)=={2} and p_explicit>0,'missing actual weighted P/B')
                if w==162:require(p_chroma>0,'missing chroma weights')
                require(reference_b>0 and ref_mmco>0 and reordered_p>0 and set(dpb_caps)=={4},'missing actual normal DPB4 pyramid / paired MMCO1')
                require(len(flags)==bcount and set(flags)==({1} if direct=='spatial' else {0,1}),'B direct syntax mismatch')
                ref=run([ff,'-v','error','-xerror','-threads','1','-i',mp4,'-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:'])
                # Neutralize only weighted_bipred_idc in PPS; same VCL and explicit P
                # tables. Pixel differences prove actual implicit B-weight use.
                def escaped(rbsp):
                    out=bytearray();zeros=0
                    for v in rbsp:
                        if zeros==2 and v<=3:out.append(3);zeros=0
                        out.append(v);zeros=zeros+1 if v==0 else 0
                    return bytes(out)
                matches=list(re.finditer(rb'\x00{2,3}\x01',coded))
                neutral=bytearray()
                for idx,m in enumerate(matches):
                    end=matches[idx+1].start() if idx+1<len(matches) else len(coded)
                    nal=coded[m.end():end]
                    if nal[0]&31==8:
                        b=Bits(nal[1:]);b.ue();b.ue();b.read(2);b.ue();b.ue();b.ue();b.read(1);pos=b.pos
                        require(b.read(2)==2,'PPS weighted idc changed')
                        b.raw[pos//8]&=~(1<<(7-pos%8))
                        nal=nal[:1]+escaped(b.raw)
                    neutral.extend(coded[m.start():m.end()]+nal)
                no_weight=run([ff,'-v','error','-xerror','-threads','1','-f','h264','-i','pipe:','-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:'],bytes(neutral))
                require(len(no_weight)==len(ref) and no_weight!=ref,'weighted bipred not exercised')
                got=run([fm,cmd,w,h,num,count],pack(records))
                extent=w*h*3//2
                require(len(got)==count*(8+extent),'output record extent')
                display=[(struct.unpack('>q',got[i:i+8])[0],got[i+8:i+8+extent]) for i in range(0,len(got),8+extent)]
                require([p for p,_ in display]==list(range(-3,count-3)),'presentation PTS order mismatch')
                require(b''.join(x for _,x in display)==ref,'B-frame reconstructed planes mismatch')
                cases.append(dict(profile=profile,b_run=bframes,direct=direct,temporal_ref_b=flags.count(0),width=w,height=h,frames=count,b_frames=bcount,keyint=keyint,reference_b=reference_b,ref_mmco=ref_mmco,mmco_p=mmco_p,reordered_p=reordered_p,paired_mmco1_operations=2*ref_mmco,p_explicit=p_explicit,p_chroma=p_chroma,implicit_changed_samples=sum(a!=b for a,b in zip(ref,no_weight)),neutralized_pps_planes_sha=sha(no_weight),decode_order_pts=pts,output_pts=[p for p,_ in display],bitstream_sha=sha(coded),planes_sha=sha(ref)))
                # Missing B (finish gap), bad DTS, PTS disagreement, missing initial IDR.
                q=list(records);pt,dt,key,au=q[2]
                for bad in [q[:2],q[:3],q[:2]+[(pt,dt,1-key,au)]+q[3:],q[:2]+[(pt,dt+1,key,au)]+q[3:],q[:2]+[(pt+1,dt,key,au)]+q[3:],q[1:]]:
                    run([fm,cmd,w,h,num,len(bad)],pack(bad),False);negative+=1
                if True:
                    run([fm,'h264-bpyramid-normal74',w,h,num,count],pack(records),False);negative+=1
                for other in [encode(3)[0],encode(2,0)[0],encode(2,1,'normal',0)[0],encode(2,1,'none')[0],encode(2,1,'strict')[0]]:
                    run([fm,cmd,w,h,num,len(other)],pack(other),False);negative+=1
    print(json.dumps(dict(profile='h264-main-high-closed-normal-bpyramid2-dpb4-explicit-P-implicit-B',binary_sha256=pins,positive_cases=cases,negative_cases=negative),indent=2))
if __name__=='__main__':main()
