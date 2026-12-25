#!/usr/bin/env python3
"""Verify normal sliding-three-reference AVC Main/High GOP7 decoder against FFmpeg 9.1.
Native encoder produces synthetic technical sources; independent FFmpeg reconstructs
each sequence and each standalone GOP. Validate actual prediction syntax and PTS.
"""
import argparse,json,re,struct,math,random
from pathlib import Path
from check_h264_sequence11 import require,sha,run,sample,Bits

def pack(records):
    return b''.join(struct.pack('>qqBI',pts,dts,key,len(au))+au for pts,dts,key,au in records)

def rank(i):
    g,j=divmod(i,7)
    return g*7+(0 if j==0 else (j-1)//3*3+[3,1,2][(j-1)%3])

def parse(data):
    out=[]
    while data:
        require(len(data)>=21,'record header')
        t,d,k,n=struct.unpack_from('>qqBI',data)
        require(n>0 and len(data)>=21+n,'record extent')
        out.append((t,d,k,data[21:21+n]))
        data=data[21+n:]
    return out

def inspect(records,pid):
    brefs=0;p3=0
    for i,(_,_,_,au) in enumerate(records):
        for nal in re.split(rb'\x00{2,3}\x01',au)[1:]:
            b=Bits(nal[1:])
            if nal[0]&31==7:
                require(b.read(8)==pid,'profile idc');b.read(16);b.ue()
                if pid==100:
                    require(b.ue()==1 and b.ue()==0 and b.ue()==0 and b.read(2)==0,'High format')
                require(b.ue()==0 and b.ue()==0 and b.ue()==4 and b.ue()==3,'SPS clock/ref cap')
            if nal[0]&31==8:
                b.ue();b.ue();require(b.read(2)==2 and b.ue()==0,'CABAC/FMO')
                require(b.ue()==2 and b.ue()==0 and b.read(1)==0 and b.read(2)==2,'PPS default refs, weighting')
            if nal[0]&31==1:
                b.ue();ty=b.ue()%5;b.ue();b.read(4);b.read(8)
                if ty==1:
                    require(b.read(1)==1,'spatial B')
                    require(b.read(1)==1 and b.ue()==0 and b.ue()==0 and b.read(2)==0,'B active refs')
                    if nal[0]&96:
                        brefs+=1;require(b.read(1)==0,'reference B sliding')
                elif ty==0:
                    require(b.read(1)==1,'P override required')
                    count=b.ue()+1
                    require(count==(1 if i%7==1 else 3),'P DPB warmup')
                    p3+=int(count==3)
                    require(b.read(2)==0,'P no list modification/MMCO')
                else:raise ValueError('unexpected non-IDR slice')
    require(brefs==2*(len(records)//7) and p3==len(records)//7,'missing actual B-reference or P multi-ref')
    return brefs,p3

def pixels(w,h,n,wave):
    if not wave:return b''.join(sample(w,h,i)for i in range(n))
    rng=random.Random(71);p=bytearray()
    for t in range(n):
        for pw,ph in [(w,h),(w//2,h//2),(w//2,h//2)]:
            for y in range(ph):
                for x in range(pw):
                    v=128+55*math.sin((x+t*2+y*0.4)/6)+30*math.cos((y+t+x*0.3)/9)+rng.randrange(-2,3)
                    p.append(round(max(16,min(235,v))))
    return bytes(p)

def main():
    p=argparse.ArgumentParser(description=__doc__)
    names=('candidate','ffmpeg','ffprobe')
    for n in names:
        p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
    a=p.parse_args();bins={n:getattr(a,n).resolve(strict=True) for n in names};pins={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n in names:require(pins[n]==getattr(a,n+'_sha'),'binary SHA mismatch')
    fm,ff,fp=bins.values()
    for n in ('ffmpeg','ffprobe'):require(run([bins[n],'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference')
    cases=[];negative=0
    for profile,pid,enc in [('Main',77,'h264-main-bpyramid-encode71'),('High',100,'h264-high-bpyramid-encode72')]:
        for w,h,n,wave in [(32,32,14,False),(64,48,21,False),(128,96,21,False),(96,64,14,True)]:
            records=parse(run([fm,enc,w,h,n],pixels(w,h,n,wave)))
            require(len(records)==n and all((p,d,k)==(rank(i)-7,i-8,int(i%7==0)) for i,(p,d,k,_) in enumerate(records)),'producer clock')
            brefs,p3=inspect(records,pid)
            def ff_decode(r):
                return run([ff,'-v','error','-xerror','-threads','1','-f','h264','-i','pipe:','-pix_fmt','yuv420p','-f','rawvideo','-threads','1','pipe:'],b''.join(x[3] for x in r))
            ref=ff_decode(records);extent=w*h*3//2
            require(len(ref)==n*extent,'oracle frame count')
            meta=json.loads(run([fp,'-v','error','-f','h264','-show_streams','-of','json','pipe:'],b''.join(x[3] for x in records)))['streams'][0]
            require((meta['profile'],meta['width'],meta['height'],meta['pix_fmt'])==(profile,w,h,'yuv420p'),'oracle profile')
            def decode(r):
                got=run([fm,'h264-bpyramid-sliding73',w,h,pid,len(r)],pack(r))
                require(len(got)==len(r)*(8+extent),'output extent')
                display=[(struct.unpack('>q',got[i:i+8])[0],got[i+8:i+8+extent]) for i in range(0,len(got),8+extent)]
                require([p for p,_ in display]==sorted(r0[0] for r0 in r),'output PTS')
                return b''.join(data for _,data in display)
            require(decode(records)==ref,'sliding pyramid reconstruction mismatch')
            for j in range(0,n,7):
                group=records[j:j+7]
                require(decode(group)==ff_decode(group)==ref[j*extent:(j+7)*extent],'standalone GOP mismatch')
            pt,dt,key,au=records[2]
            for bad in [records[:6],records[:8],records[1:],records[:2]+[(pt+1,dt,key,au)]+records[3:],records[:2]+[(pt,dt+1,key,au)]+records[3:],records[:2]+[(pt,dt,1-key,au)]+records[3:],records[:2]+[records[3],records[2]]+records[4:]]:
                run([fm,'h264-bpyramid-sliding73',w,h,pid,len(bad)],pack(bad),False);negative+=1
            for other in ['h264-bpyramid-strict70','h264-b4-implicit68']:
                run([fm,other,w,h,pid,n],pack(records),False);negative+=1
            run([fm,'h264-bpyramid-sliding73',w,h,100 if pid==77 else 77,n],pack(records),False);negative+=1
            for bad_w,bad_h in [(144,h),(w+2,h)]:
                run([fm,'h264-bpyramid-sliding73',bad_w,bad_h,pid,n],pack(records),False);negative+=1
            # Non-reference pyramid leaf source has different SPS and active count.
            nonref='h264-main-b2-gop-encode59' if pid==77 else 'h264-high-b2-gop-encode58'
            foreign=run([fm,nonref,w,h,n],pixels(w,h,n,wave))
            run([fm,'h264-bpyramid-sliding73',w,h,pid,n],foreign,False);negative+=1
            cases.append(dict(profile=profile,width=w,height=h,frames=n,reference_b=brefs,three_active_ref_p=p3,standalone_gops=n//7,planes_sha=sha(ref),packet_sha=sha(pack(records)),wave=wave))
    print(json.dumps(dict(profile='h264-main-high-implicit-b-pyramid-sliding3-gop7',binary_sha256=pins,positive_cases=cases,negative_cases=negative),indent=2))
if __name__=='__main__':main()
