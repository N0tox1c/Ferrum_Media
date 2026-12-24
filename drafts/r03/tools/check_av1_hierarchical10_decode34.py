#!/usr/bin/env python3
"""Native AV1 hierarchical temporal-unit decoder vs FFmpeg 9.1/libdav1d."""
import argparse,hashlib,json,math,struct,subprocess,sys
sys.dont_write_bytecode=True
from pathlib import Path
def need(test,msg):
    if not test:raise ValueError(msg)
def sha(x):return hashlib.sha256(x).hexdigest()
def run(cmd,b=b'',success=True):
    p=subprocess.run(list(map(str,cmd)),input=b,capture_output=True,timeout=240)
    need((p.returncode==0)==success,str(cmd[1:])+' '+str(p.returncode)+' '+repr(p.stderr[:500]))
    if not success:need(p.returncode>0 and not p.stdout,'unclean negative result')
    return p.stdout
from check_av1_hierarchical10_33 import frame
def unpack(data,n):
    packets=[]
    for _ in range(n):
        need(len(data)>=4,'missing TU')
        k=int.from_bytes(data[:4],'big');need(0<k<=524288 and len(data)>=4+k,'TU extent')
        packets.append(data[4:4+k]);data=data[4+k:]
    need(not data,'trailing TU');return packets
def inspect(data):
    i=0;types=[];seq=0;hidden=0;existing=0;visible=0;key=0
    while i<len(data):
        h=data[i];i+=1;need(h&0x87==2,'OBU framing')
        t=h>>3&15;n=0
        for j in range(4):
            need(i<len(data),'truncated OBU length');b=data[i];i+=1;n|=(b&127)<<(7*j)
            if b<128:break
        else:raise ValueError('bad OBU size')
        need(i+n<=len(data),'truncated OBU');p=data[i:i+n];i+=n;types.append(t)
        if t==2:need(len(types)==1 and not p,'TD first')
        elif t==1:need(len(types)==2 and p and p[0]>>3==0,'Main sequence');seq+=1
        elif t==3:need(p and p[0]&128,'show-existing header');existing+=1;visible+=1
        elif t==6:
            need(p and p[0]&128==0 and p[0]>>5&3<=1,'I/P frame OBU')
            if p[0]&16:visible+=1;key+=int(p[0]>>5&3==0)
            else:hidden+=1
        else:raise ValueError('unknown OBU')
    need(types[0]==2 and visible==1 and seq==key and types[-1] in (3,6),'one shown frame per TU')
    return key,hidden,existing
def ivf(w,h,packets):
    return b'DKIF'+struct.pack('<HH4sHHIIII',0,32,b'AV01',w,h,25,1,len(packets),0)+b''.join(struct.pack('<IQ',len(p),i)+p for i,p in enumerate(packets))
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
        expected=decode(data);need(len(expected)==len(raw),'oracle decoded extent')
        got=run([fm,'av1-hierarchical10-decode34',w,h,n],packed)
        need(len(got)==len(expected),'native output extent')
        diff=[abs(x[0]-y[0])for x,y in zip(struct.iter_unpack("<H",got),struct.iter_unpack("<H",expected))];peak=max(diff);rms=math.sqrt(sum(x*x for x in diff)/len(diff));need(peak==0 and rms==0,f'native differential {w}x{h} n={n}: {peak}/{rms}')
        for start in keys[1:]:
            suffix=b''.join(struct.pack('>I',len(p))+p for p in packets[start:])
            got=run([fm,'av1-hierarchical10-decode34',w,h,n-start],suffix)
            need(got==expected[start*w*h*3:]==decode(ivf(w,h,packets[start:])),'native+oracle closed GOP restart mismatch')
        cases.append(dict(w=w,h=h,n=n,keys=len(keys),hidden=hidden,show_existing=existing,closed_restarts=len(keys)-1,plane_bytes=len(expected),peak=peak,rms=rms,decoded_sha=sha(expected),ivf_sha=sha(data)))
    # Invalid temporal units must reject rather than emit truncated/duplicate output.
    rec=lambda p:struct.pack('>I',len(p))+p
    first=packets[0];inter=packets[1];sei=next(p for p in packets if inspect(p)[2]>0)
    for name,w,h,n,data in [('first-inter',32,32,1,rec(inter)),('first-show-existing',32,32,1,rec(sei)),('wrong-shape',34,32,1,rec(first)),('truncated',32,32,1,rec(first)[:-1]),('trailing',32,32,1,rec(first)+b'x'),('second-TD',32,32,1,rec(first+b'\x12\x00')),('out-of-order',32,32,2,rec(first)+rec(sei)),('frame-cap',32,32,33,packed)]:
        run([fm,'av1-hierarchical10-decode34',w,h,n],data,False);neg.append(name)
    wrong_depth=run([fm,'av1-hierarchical-encode',32,32,1],bytes(1536))
    run([fm,'av1-hierarchical10-decode34',32,32,1],wrong_depth,False);neg.append('wrong-depth')
    run([fm,'av1-hierarchical-decode',32,32,1],rec(first),False);neg.append('wrong-depth-inverse')
    print(json.dumps(dict(profile='Native AV1 Main 10-bit I420 hierarchical GOP8 decoder; exact fixed-rate display order and hidden refs/show-existing',hashes=hashes,cases=cases,rejected=neg,frames=sum(x['n'] for x in cases),hidden=sum(x['hidden'] for x in cases),show_existing=sum(x['show_existing'] for x in cases),plane_bytes=sum(x['plane_bytes'] for x in cases)),indent=2))
if __name__=='__main__':main()
