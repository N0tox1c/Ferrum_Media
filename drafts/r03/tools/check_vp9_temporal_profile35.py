#!/usr/bin/env python3
"""Independent libvpx two-pass VP9 alt-ref/show-existing input, exact native vs FFmpeg 9.1."""
import argparse,hashlib,json,struct,subprocess,tempfile
from pathlib import Path
def need(test,msg):
    if not test:raise ValueError(msg)
def sha(x):return hashlib.sha256(x).hexdigest()
def run(cmd,b=b'',success=True):
    p=subprocess.run(list(map(str,cmd)),input=b,capture_output=True,timeout=240)
    need((p.returncode==0)==success,str(cmd[1:])+' '+str(p.returncode)+' '+repr(p.stderr[:500]))
    if not success:need(p.returncode>0 and not p.stdout,'unclean negative result')
    return p.stdout
def clip(w,h,n,fmt):
    sx,sy,depth=fmt
    return b''.join(struct.pack('<H',((16+((x*5+y*3+13*t+q*31+(64 if (x-t*3)%23<7 else 0))%220))<<(depth-8))+(x+y)%4)
                    for t in range(n)for q,(pw,ph) in enumerate([(w,h),(w//sx,h//sy),(w//sx,h//sy)]) for y in range(ph)for x in range(pw))
def split(d):
    need(d,'empty coded packet')
    if len(d)>2 and d[-1]&0xe0==0xc0:
        m=d[-1];n=(m&7)+1;mag=((m>>3)&3)+1;k=2+n*mag
        if len(d)>=k and d[-k]==m:
            z=[int.from_bytes(d[-k+1+i*mag:-k+1+(i+1)*mag],'little')for i in range(n)];ps=[];off=0
            for x in z:
                need(x>0 and off+x<=len(d)-k,'bad superframe extents')
                ps.append(d[off:off+x]);off+=x
            need(off==len(d)-k,'superframe index sum');return ps
    return [d]
def inspect(p,prof):
    fs=split(p);types=[]
    for x in fs:
        need(x[0]&0xf0==(0xb0 if prof==3 else 0x90),'negotiated profile')
        shift=1 if prof==3 else 0
        if shift:need(x[0]&8==0,'reserved profile bit')
        types.append('S' if x[0]&(8>>shift) else 'H' if not x[0]&(2>>shift) else 'K' if not x[0]&(4>>shift) else 'P')
    need(types[-1] in ('S','K','P') and all(x=='H' for x in types[:-1]),'one shown last frame')
    return types
def unpack_ivf(d):
    need(d[:4]==b'DKIF' and d[8:12]==b'VP90','IVF magic/codec');pos=32;packets=[];pts=[]
    while pos<len(d):
        need(pos+12<=len(d),'IVF header')
        n,i=struct.unpack_from('<IQ',d,pos);pos+=12
        need(0<n<=524288 and pos+n<=len(d),'IVF extent')
        packets.append(d[pos:pos+n]);pts.append(i);pos+=n
    need(pts==list(range(len(pts))),'IVF packet PTS');return packets
def ivf(w,h,p):
    return b'DKIF'+struct.pack('<HH4sHHIIII',0,32,b'VP90',w,h,25,1,len(p),0)+b''.join(struct.pack('<IQ',len(x),i)+x for i,x in enumerate(p))
def records(p):
    return b''.join(struct.pack('>I',len(x))+x for x in p)
def generate(gen,w,h,n,alt,g,pix,fmt):
    raw=clip(w,h,n,fmt)
    with tempfile.TemporaryDirectory(prefix='vp9-altref32-') as td:
        opt=[gen,'-v','error','-f','rawvideo','-pix_fmt',pix,'-s',f'{w}x{h}','-r','25','-i','pipe:0','-an','-c:v','libvpx-vp9','-threads','1','-cpu-used','2','-lag-in-frames','16','-auto-alt-ref',str(alt),'-g',str(g),'-colorspace','bt470bg','-color_range','tv','-b:v','150k','-passlogfile',td+'/log']
        run(opt+['-pass','1','-f','null','-'],raw)
        return run(opt+['-pass','2','-f','ivf','pipe:1'],raw)
def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ['candidate','ffmpeg','ffprobe']:
        parser.add_argument('--'+name,required=True,type=Path);parser.add_argument('--'+name+'-sha',required=True)
    parser.add_argument('--fixture-generator',required=True,type=Path)
    parser.add_argument('--profile',required=True,choices=('42210','42012','44412'))
    parser.add_argument('--fixture-generator-sha',required=True)
    a=parser.parse_args();pix,fmt,prof={'42210':('yuv422p10le',(2,1,10),3),'42012':('yuv420p12le',(2,2,12),2),'44412':('yuv444p12le',(1,1,12),3)}[a.profile];extent=wbytes=lambda w,h:(w*h+2*w//fmt[0]*h//fmt[1])*2
    fm,ff,fp,gen=[getattr(a,x).resolve(strict=True) for x in ('candidate','ffmpeg','ffprobe','fixture_generator')]
    hashes={n:sha(p.read_bytes()) for n,p in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp),('fixture_generator',gen)]}
    for n in ('candidate','ffmpeg','ffprobe','fixture_generator'):need(hashes[n]==getattr(a,n+'_sha'),'binary hash mismatch: '+n)
    for p in (ff,fp):need(run([p,'-version']).splitlines()[0].startswith((p.name+' version 9.1 ').encode()),'wrong oracle')
    cases=[];neg=[]
    for w,h,n,alt,g in [(96,64,24,1,24),(160,96,32,2,32),(160,96,32,6,16)]:
        data=generate(gen,w,h,n,alt,g,pix,fmt);packets=unpack_ivf(data);need(len(packets)==n,'independent packet count')
        stats=[inspect(p,prof)for p in packets];hidden=sum(x.count('H')for x in stats);existing=sum(x.count('S')for x in stats);keys=[i for i,x in enumerate(stats)if x[-1]=='K']
        need(hidden>0 and keys[0]==0 and (alt==1 or existing>0),'true alt-ref/show-existing required')
        need((g>=n and keys==[0]) or (g<n and keys==list(range(0,n,g))),'expected independent key interval')
        probe=json.loads(run([fp,'-v','error','-f','ivf','-show_packets','-show_frames','-show_streams','-show_entries','packet=pts,flags:frame=pts,key_frame,width,height:stream=codec_name,profile,width,height,pix_fmt,color_range,color_space','-of','json','-i','pipe:0'],data))
        stream=probe['streams'][0]
        need((stream['codec_name'],stream['profile'],stream['width'],stream['height'],stream['pix_fmt'],stream['color_range'],stream['color_space'])==('vp9',f'Profile {prof}',w,h,pix,'tv','bt470bg'),'oracle negotiated stream')
        events=probe['packets_and_frames'];pp=[r for r in events if r['type']=='packet'];ffr=[r for r in events if r['type']=='frame']
        need([int(x['pts'])for x in pp]==list(range(n)) and [i for i,x in enumerate(pp)if 'K'in x['flags']]==keys,'oracle packet timing/key')
        need([int(x['pts'])for x in ffr]==list(range(n)) and [i for i,x in enumerate(ffr)if x['key_frame']]==keys and all(x['width']==w and x['height']==h for x in ffr),'oracle displayed order/key/geometry')

        dec=lambda d:run([ff,'-v','error','-xerror','-c:v','vp9','-threads','1','-f','ivf','-i','pipe:0','-fps_mode','passthrough','-pix_fmt',pix,'-f','rawvideo','pipe:1'],d)
        expected=dec(data);got=run([fm,'vp9-temporal-profile35',a.profile,w,h,n],records(packets))
        need(len(got)==len(expected)==extent(w,h)*n,'display frame count/extent')
        e=[abs(x[0]-y[0])for x,y in zip(struct.iter_unpack('<H',got),struct.iter_unpack('<H',expected))];peak=max(e);rms=(sum(x*x for x in e)/len(e))**.5
        need(peak==0 and rms==0,f'native differential {w}x{h} alt{alt}: {peak}/{rms}')
        for start in keys[1:]:
            got=run([fm,'vp9-temporal-profile35',a.profile,w,h,n-start],records(packets[start:]))
            need(got==expected[start*extent(w,h):]==dec(ivf(w,h,packets[start:])),'native+oracle key restart mismatch')
        cases.append(dict(w=w,h=h,n=n,alt_ref=alt,hidden=hidden,show_existing=existing,keys=len(keys),closed_restarts=len(keys)-1,bytes=len(expected),peak=peak,rms=rms,decoded_sha=sha(expected),ivf_sha=sha(data)))
    first=packets[0];alternate=next(p for p in packets if len(split(p))>1);hidden=split(alternate)[0];show=next(p for p in packets if inspect(p,prof)[-1]=='S')
    sf=lambda ps:b''.join(ps)+bytes([0xc0+(len(ps)-1)+8])+b''.join(len(p).to_bytes(2,'little')for p in ps)+bytes([0xc0+(len(ps)-1)+8])
    rec=lambda p:records([p])
    malformed=bytearray(alternate);m=malformed[-1];mag=((m>>3)&3)+1;ix=2+((m&7)+1)*mag;malformed[-ix+1]^=1
    for name,ww,hh,nn,data in [('first-inter',w,h,1,rec(packets[1])),('first-show-existing',w,h,1,rec(show)),('wrong-shape',w+2,h,1,rec(first)),('truncated',w,h,1,rec(first)[:-1]),('trailing',w,h,1,rec(first)+b'x'),('hidden-only',w,h,2,rec(first)+rec(hidden)),('multiple-shown',w,h,1,rec(sf([first,first]))),('index-mismatch',w,h,2,rec(first)+rec(malformed)),('frame-cap',w,h,33,records(packets))]:
        run([fm,'vp9-temporal-profile35',a.profile,ww,hh,nn],data,False);neg.append(name)
    run([fm,'vp9-temporal10-decode34',w,h,1],rec(first),False);neg.append('wrong-depth/chroma')
    print(json.dumps(dict(profile=f'VP9 Profile {prof} {pix} temporal superframe decoder, independently generated hidden ALTREF and show-existing',hashes=hashes,cases=cases,rejected=neg,frames=sum(x['n']for x in cases),hidden=sum(x['hidden']for x in cases),show_existing=sum(x['show_existing']for x in cases),bytes=sum(x['bytes']for x in cases)),indent=2))
if __name__=='__main__':main()
