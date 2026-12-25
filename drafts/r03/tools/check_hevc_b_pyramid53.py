#!/usr/bin/env python3
"""Qualify bounded HEVC B-picture presentation order with explicit container clock."""
import argparse,json,struct,tempfile,subprocess,re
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
        for profile in ['main','main10']:
            for w,h,count,keyint in [(64,48,9,48),(96,64,17,48),(128,96,25,48),(64,64,33,48)]:
                fmt='yuv420p' if profile=='main' else 'yuv420p10le'
                command='hevc-pyramid8-single-mid-decode' if profile=='main' else 'hevc-main10-pyramid8-single-mid-decode'
                raw=b''.join(sample(w,h,i) for i in range(count)) if profile=='main' else b''.join(struct.pack('<H',(v<<2)|((i+j)%4)) for i in range(count) for j,v in enumerate(sample(w,h,i)))
                def encode(bframes,weightb=0,pyramid=1):
                    settings=f'bframes={bframes}:rc-lookahead=8:b-adapt=0:b-pyramid={pyramid}:ref=1:weightp=0:weightb={weightb}:open-gop=0:keyint={keyint}:min-keyint={keyint}:scenecut=0:wpp=0:frame-threads=1:pools=none:repeat-headers=1:log-level=error'
                    run([gen,'-v','error','-y','-f','rawvideo','-pix_fmt',fmt,'-s',f'{w}x{h}','-r','25','-i','pipe:','-c:v','libx265','-preset','ultrafast','-threads','1','-profile:v',profile,'-x265-params',settings,'-video_track_timescale','25',mp4],raw)
                    probe=json.loads(run([fp,'-v','error','-select_streams','v','-show_packets','-show_streams','-of','json',mp4]))
                    packets=probe['packets'];s=probe['streams'][0]
                    require(len(packets)==count and s['time_base']=='1/25','source MP4 clock/count')
                    require((s['profile'],s['width'],s['height'],s['pix_fmt'])==('Main' if profile=='main' else 'Main 10',w,h,fmt),'source profile mismatch')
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
                trace=subprocess.run([str(ff),'-v','info','-f','hevc','-i','pipe:','-c','copy','-bsf:v','trace_headers','-f','null','-'],input=coded,capture_output=True,timeout=60)
                require(trace.returncode==0,'trace_headers failed')
                future=len(re.findall(rb'used_by_curr_pic_s1_flag\[\d+\].*?= 1',trace.stderr))
                require(future>=bcount,'missing actual positive future reference flags')
                ref=run([ff,'-v','error','-xerror','-threads','1','-i',mp4,'-pix_fmt',fmt,'-f','rawvideo','-threads','1','pipe:'])
                if profile=='main10': require(any(v&3 for v, in struct.iter_unpack('<H',ref)),'no 10-bit precision')
                got=run([fm,command,w,h,count],pack(records))
                extent=w*h*3//2*(1 if profile=='main' else 2)
                require(len(got)==count*(8+extent),'output record extent')
                display=[(struct.unpack('>q',got[i:i+8])[0],got[i+8:i+8+extent]) for i in range(0,len(got),8+extent)]
                require([p for p,_ in display]==list(range(-3,count-3)),'presentation PTS order mismatch')
                require(b''.join(x for _,x in display)==ref,'B-frame reconstructed planes mismatch')
                cases.append(dict(profile=profile,width=w,height=h,frames=count,b_frames=bcount,future_reference_flags=future,keyint=keyint,decode_order_pts=pts,output_pts=[p for p,_ in display],bitstream_sha=sha(coded),planes_sha=sha(ref)))
                # Missing B (finish gap), bad DTS, PTS disagreement, missing initial IDR.
                q=list(records);pt,dt,key,au=q[2]
                for bad in [q[:2],q[:2]+[(pt,dt+1,key,au)]+q[3:],q[:2]+[(pt+1,dt,key,au)]+q[3:],q[1:]]:
                    run([fm,command,w,h,len(bad)],pack(bad),False);negative+=1
                run([fm,'hevc-main10-pyramid8-single-mid-decode' if profile=='main' else 'hevc-pyramid8-single-mid-decode',w,h,count],pack(records),False);negative+=1
                for other in [encode(1)[0],encode(7,1)[0],encode(7,0,0)[0]]:
                    run([fm,command,w,h,len(other)],pack(other),False);negative+=1
    print(json.dumps(dict(profile='hevc-main-main10-b-pyramid8-single-mid-reorder',binary_sha256=pins,positive_cases=cases,negative_cases=negative),indent=2))
if __name__=='__main__':main()
