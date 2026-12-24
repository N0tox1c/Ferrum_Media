#!/usr/bin/env python3
"""HEVC Main low-delay I/P sequence, independent FFmpeg 9.1 decode/quality."""
import argparse,hashlib,json,struct,subprocess
from pathlib import Path
def need(test,msg):
    if not test: raise ValueError(msg)
def sha(x): return hashlib.sha256(x).hexdigest()
def run(cmd,b=b'',success=True):
    p=subprocess.run(list(map(str,cmd)),input=b,capture_output=True,timeout=90)
    need((p.returncode==0)==success, str(cmd[1:])+' '+str(p.returncode)+' '+repr(p.stderr[:300]))
    if not success: need(p.returncode>0 and not p.stdout,'unclean negative result')
    return p.stdout
def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ['candidate','ffmpeg','ffprobe']:
        parser.add_argument('--'+name,required=True,type=Path);parser.add_argument('--'+name+'-sha',required=True)
    
    a=parser.parse_args();fm,ff,fp=[getattr(a,x).resolve(strict=True) for x in ('candidate','ffmpeg','ffprobe')]
    hashes={n:sha(p.read_bytes()) for n,p in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]}
    for n in ('candidate','ffmpeg','ffprobe'):need(hashes[n]==getattr(a,n+'_sha'),'binary hash mismatch: '+n)
    for p in (ff,fp):need(run([p,'-version']).splitlines()[0].startswith((p.name+' version 9.1 ').encode()),'wrong oracle')
    cases=[];neg=[]
    encoded=[]
    for w,h,n in [(16,16,9),(32,32,10),(64,48,5),(128,96,2)]:
        raw=b''.join(bytes(16+(x*2+y*3+i*2)%220 for y in range(h) for x in range(w))
                +bytes(32+(x*3+y*2+i)%188 for y in range(h//2) for x in range(w//2))
                +bytes(48+(x*2-y*3-i)%173 for y in range(h//2) for x in range(w//2))
                for i in range(n))
        packed=run([fm,'hevc-sequence-encode',w,h,n],raw);p=0;packets=[]
        for i in range(n):
            k=struct.unpack_from('>I',packed,p)[0];data=packed[p+4:p+4+k];p+=4+k
            need(0<k<=524288 and len(data)==k,'encoded packet bounds');packets.append(data)
        need(p==len(packed),'encoded trailing bytes')
        annexb=b''.join(packets)
        observed=json.loads(run([fp,'-v','error','-show_frames','-show_streams','-of','json','-f','hevc','-i','pipe:0'],annexb))
        probe=observed['frames'];need(len(probe)==n,'frame count')
        need(observed['streams'][0]['profile']=='Main','main profile')
        need(all((x['width'],x['height'],x['pix_fmt'])==(w,h,'yuv420p') for x in probe),'frame geometry')
        need([i for i,x in enumerate(probe) if x['key_frame']]==list(range(0,n,8)), 'encoded GOP')
        need([x['pict_type'] for x in probe]==['I' if i%8==0 else 'P' for i in range(n)], 'I/P picture types')
        expected=run([ff,'-v','error','-xerror','-threads','1','-f','hevc','-i','pipe:0','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],annexb)
        need(len(raw)==len(expected),'encoded reconstruction extent')
        error=[abs(x-y) for x,y in zip(raw,expected)];peak=max(error);rms=(sum(x*x for x in error)/len(error))**.5
        need(peak<=20 and rms<=5,f'encoded quality limit: {w}x{h} peak={peak} rms={rms}')
        encoded.append(dict(w=w,h=h,n=n,inter=n-len(range(0,n,8)),bytes=len(expected),peak=peak,rms=rms,reconstruction_sha=sha(expected),annexb_sha=sha(annexb)))
    for name,w,h,n,data in [('short',16,16,2,bytes(384)),('odd',17,16,1,bytes(420)),('excess',16,16,33,bytes(384*33)),('zero',16,16,0,bytes(1))]:
        run([fm,'hevc-sequence-encode',w,h,n],data,False);neg.append(name)
    print(json.dumps(dict(profile='HEVC Main IDR + TRAIL_R P, GOP8 I420 fixed QP12 one reference',hashes=hashes,cases=encoded,rejected=neg,frames=sum(x['n'] for x in encoded),inter=sum(x['inter'] for x in encoded),plane_bytes=sum(x['bytes'] for x in encoded)),indent=2))
if __name__=='__main__':main()
