#!/usr/bin/env python3
"""Verify independent HEVC RExt high-depth weighted GOP8 single-midpoint reference pyramid with up to three active references."""
import argparse,json,struct,tempfile,re,subprocess
from pathlib import Path
from check_h264_sequence11 import require,sha,run,sample

def pack(records):
    return b''.join(struct.pack('>qqBI',pts,dts,key,len(au))+au for pts,dts,key,au in records)

def main():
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
        mp4=Path(td)/'sample.mp4';rawpath=Path(td)/'sample.hevc'
        for profile,fmt,name,depth,chroma in [('main12','yuv420p12le','42012',12,1),('main422-10','yuv422p10le','42210',10,2),('main444-12','yuv444p12le','44412',12,3)]:
            for w,h,count,keyint in [(64,48,9,48),(96,64,17,48),(128,96,25,48),(64,64,33,48)]:
                command='hevc-rext-pyramid8-weighted82'
                def faded(i):
                    y=sample(w,h,i)[:w*h]
                    dims=((w,h),(w//2 if chroma<3 else w,h//2 if chroma==1 else h),(w//2 if chroma<3 else w,h//2 if chroma==1 else h))
                    gain=55+(i%13)*13
                    for p,(pw,ph) in enumerate(dims):
                        for yy in range(ph):
                            for xx in range(pw):
                                v=y[yy*w+xx] if p==0 else 80+(xx*3+yy*5+p*7+i*2)%96
                                shift=depth-8
                                q=(v<<shift)|((i+xx+yy+p)% (1<<shift))
                                q=max(16<<shift,min(235<<shift,q*gain//128 if p==0 else q+(i%13-4)*(5<<shift)))
                                yield struct.pack('<H',q)
                raw=b''.join(b for i in range(count) for b in faded(i))
                refs=1 if (w,h)==(64,48) else (3 if w==128 else 2)
                def encode(bframes,weightb=1,pyramid=1,weightp=1,ref=None):
                    settings=f'bframes={bframes}:rc-lookahead=8:b-adapt=0:b-pyramid={pyramid}:ref={refs if ref is None else ref}:weightp={weightp}:weightb={weightb}:open-gop=0:keyint={keyint}:min-keyint={keyint}:scenecut=0:wpp=0:frame-threads=1:pools=none:repeat-headers=1:log-level=error'
                    run([gen,'-v','error','-y','-f','rawvideo','-pix_fmt',fmt,'-s',f'{w}x{h}','-r','25','-i','pipe:','-c:v','libx265','-preset','ultrafast','-threads','1','-profile:v',profile,'-x265-params',settings,'-video_track_timescale','25',mp4],raw)
                    probe=json.loads(run([fp,'-v','error','-select_streams','v','-show_packets','-show_streams','-of','json',mp4]))
                    packets=probe['packets'];s=probe['streams'][0]
                    require(len(packets)==count and s['time_base']=='1/25','source MP4 clock/count')
                    require((s['profile'],s['width'],s['height'],s['pix_fmt'])==('Rext',w,h,fmt),'source profile mismatch')
                    # Strip only user-data SEI from elementary oracle copy. VCL
                    # and parameter NALs remain identical to container packets.
                    coded=run([ff,'-v','error','-i',mp4,'-map','0:v','-c','copy','-bsf:v','hevc_mp4toannexb,filter_units=remove_types=39|40','-f','hevc','pipe:'])
                    rawpath.write_bytes(coded)
                    ps=json.loads(run([fp,'-v','error','-f','hevc','-show_packets','-of','json',rawpath]))['packets']
                    require(len(ps)==count,'Annex-B packet count')
                    aus=[coded[int(x['pos']):int(x['pos'])+int(x['size'])] for x in ps]
                    require(b''.join(aus)==coded,'incomplete Annex-B packets')
                    records=[(int(x['pts'])-3,int(x['dts'])-3,int('K'in x['flags']),au) for x,au in zip(packets,aus)]
                    require(all(int(x['duration'])==1 for x in packets),'non-unit duration')
                    return records,coded
                records,coded=encode(7)
                pts=[x[0] for x in records]
                require(any(y<x for x,y in zip(pts,pts[1:])) and sorted(pts)==list(range(-3,count-3)),'no actual nonmonotone presentation timing')
                frames=json.loads(run([fp,'-v','error','-select_streams','v','-show_frames','-show_entries','frame=pict_type,pts','-of','json',mp4]))['frames']
                bcount=sum(x['pict_type']=='B' for x in frames)
                require(len(frames)==count and bcount==7*(count-1)//8,'reference source lacks seven B pictures per anchor')
                require(pts==[-3]+[j-3 for a in range(8,count,8) for j in (a,a-4,a-7,a-6,a-5,a-3,a-2,a-1)],'unexpected decode order')
                # Extract NAL types from the independently demuxed access units.
                import re
                types=[[(x[0]>>1)&63 for x in re.split(b'\x00\x00\x00?\x01',au) if x] for _,_,_,au in records]
                require(types[0][-1]==20 and all(types[i]==[0 if (i-1)%8>=2 else 1] for i in range(1,count)),'no independently encoded reference B picture')
                ref=run([ff,'-v','error','-xerror','-threads','1','-i',mp4,'-pix_fmt',fmt,'-f','rawvideo','-threads','1','pipe:'])
                require(any(v&((1<<(depth-8))-1) for v, in struct.iter_unpack('<H',ref)),'no true high-bit-depth precision')
                trace=subprocess.run([str(ff),'-v','info','-f','hevc','-i','pipe:','-c:v','copy','-bsf:v','trace_headers','-f','null','-'],input=coded,capture_output=True,timeout=60)
                require(trace.returncode==0,'independent HEVC trace failure')
                log=trace.stderr.decode(errors='replace')
                require(re.search(r'weighted_pred_flag.*= 1',log) and re.search(r'weighted_bipred_flag.*= 1',log),'missing PPS weighting flags')
                p_luma=b_luma=p_chroma=b_chroma=refb_luma=0
                max_active=1;multiref_weighted=0;multiref_weighted_b=0
                for sl in re.split(r'Slice Segment Header',log)[1:]:
                    m=re.search(r'slice_type\s+\S+\s+= (\d+)\b',sl)
                    if not m:continue
                    ty=int(m[1])
                    if ty not in (0,1):continue
                    active=[int(m)+1 for m in re.findall(r'num_ref_idx_l[01]_active_minus1.*?= (\d+)\b',sl)]
                    max_active=max(max_active,*active) if active else max_active
                    luma=len(re.findall(r'(?:delta_luma_weight|luma_offset)_l[01]\[\d+\].*?= (?:-?[1-9]\d*)\b',sl))
                    chroma_nonzero=len(re.findall(r'(?:delta_chroma_weight|delta_chroma_offset)_l[01]\[\d+\]\[\d+\].*?= (?:-?[1-9]\d*)\b',sl))
                    if ty==1:p_luma+=luma;p_chroma+=chroma_nonzero
                    else:b_luma+=luma;b_chroma+=chroma_nonzero
                    if active and max(active)>1 and luma:
                        multiref_weighted+=1
                        if ty==0:multiref_weighted_b+=1
                require(p_luma>0 and b_luma>0,'nonidentity P/B luma weights absent')
                if w==96:require(p_chroma>0 and b_chroma>0,'nonidentity P/B chroma weights absent')
                require(max_active>1 and multiref_weighted_b>0,'actual multireference weighted B slice absent')
                if refs==3:require(max_active==3,'three active references absent')
                got=run([fm,command,name,w,h,count],pack(records))
                extent=w*h*[0,3,4,6][chroma]
                require(len(got)==count*(8+extent),'output record extent')
                display=[(struct.unpack('>q',got[i:i+8])[0],got[i+8:i+8+extent]) for i in range(0,len(got),8+extent)]
                require([p for p,_ in display]==list(range(-3,count-3)),'presentation PTS order mismatch')
                require(b''.join(x for _,x in display)==ref,'B-frame reconstructed planes mismatch')
                b_low_bits=sum(sum((v&((1<<(depth-8))-1))!=0 for v in ref[i*extent:(i+1)*extent:2]) for i,f in enumerate(frames) if f['pict_type']=='B')
                require(b_low_bits>0,'B pictures lack high-bit-depth precision')
                cases.append(dict(profile=profile,width=w,height=h,frames=count,b_frames=bcount,reference_b=(count-1)//8,refs_setting=refs,max_active=max_active,multiref_weighted=multiref_weighted,multiref_weighted_b=multiref_weighted_b,p_luma=p_luma,b_luma=b_luma,p_chroma=p_chroma,b_chroma=b_chroma,b_low_bits=b_low_bits,keyint=keyint,decode_order_pts=pts,output_pts=[p for p,_ in display],bitstream_sha=sha(coded),planes_sha=sha(ref)))
                # Missing B (finish gap), bad DTS, PTS disagreement, missing initial IDR.
                q=list(records);pt,dt,key,au=q[2]
                for bad in [q[:2], q[:-1], q[:2]+[(pt,dt,key,au[:5])]+q[3:],q[:2]+[(pt,dt+1,key,au)]+q[3:],q[:2]+[(pt+1,dt,key,au)]+q[3:],q[1:]]:
                    run([fm,command,name,w,h,len(bad)],pack(bad),False);negative+=1
                run([fm,command,name,w,h,count],pack(records)+b'junk',False);negative+=1
                run([fm,command,'42210' if name!='42210' else '44412',w,h,count],pack(records),False);negative+=1
                run([fm,"hevc-rext-pyramid4-weighted81",name,w,h,count],pack(records),False);negative+=1
                for other in [encode(1)[0],encode(3)[0],encode(7,0)[0],encode(7,1,1,0)[0],encode(7,1,0)[0]]:
                    run([fm,command,name,w,h,len(other)],pack(other),False);negative+=1
    for name,w,h,count in [('44412',128,128,41),('44412',130,128,9),('44412',128,128,5),('44410',64,48,9)]:
        run([fm,command,name,w,h,count],b'',False);negative+=1
    print(json.dumps(dict(profile='hevc-rext-weighted-multiref-pyramid8-single-mid-reorder',binary_sha256=pins,positive_cases=cases,negative_cases=negative),indent=2))
if __name__=='__main__':main()
