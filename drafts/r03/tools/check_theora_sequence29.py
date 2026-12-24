#!/usr/bin/env python3
"""Theora header+data packet cross decode using pinned FFmpeg 9.1."""
import argparse,hashlib,json,struct,subprocess
from pathlib import Path
def need(test,msg):
    if not test: raise ValueError(msg)
def sha(x):return hashlib.sha256(x).hexdigest()
def run(cmd,b=b'',success=True):
    p=subprocess.run(list(map(str,cmd)),input=b,capture_output=True,timeout=90)
    need((p.returncode==0)==success,str(cmd[1:])+' '+str(p.returncode)+' '+repr(p.stderr[:500]))
    if not success:need(p.returncode>0 and not p.stdout,'unclean negative result')
    return p.stdout
def crc(data):
    c=0
    for v in data:
        c^=v<<24
        for _ in range(8):c=((c<<1)^ (0x04c11db7 if c&0x80000000 else 0))&0xffffffff
    return c
def ogg(headers,packets):
    out=b''
    shift=(int.from_bytes(headers[0][-2:],'big')>>5)&31
    for i,p in enumerate(headers+packets):
        lace=bytes([255]*(len(p)//255)+[len(p)%255])
        need(len(lace)<=255,'packet spans pages outside fixture')
        gp=0 if i<3 else (((i-3)//8*8+1)<<shift)|((i-3)%8)
        flags=2 if i==0 else 4 if i==len(headers)+len(packets)-1 else 0
        page=b'OggS'+bytes([0,flags])+struct.pack('<QIII',gp,1234,i,0)+bytes([len(lace)])+lace+p
        out+=page[:22]+struct.pack('<I',crc(page))+page[26:]
    return out
def pack(h,p):
    return b''.join(struct.pack('>H',len(x))+x for x in h)+b''.join(struct.pack('>I',len(x))+x for x in p)
def unpack(b,n):
    h=[];p=[]
    for k,out in [(2,h)]*3+[(4,p)]*n:
        v=int.from_bytes(b[:k],'big');need(0<v<=524288 and len(b)>=k+v,'packed extent');out.append(b[k:k+v]);b=b[k+v:]
    need(not b,'packed trailing');return h,p
def rawclip(w,h,n):
    return b''.join(bytes(48+(x*2+y*3+i*5)%144 for y in range(h) for x in range(w))
       +bytes(80+(x*3+y*2+i*3)%100 for y in range(h//2) for x in range(w//2))
       +bytes(90+(x*2-y*3-i*4)%100 for y in range(h//2) for x in range(w//2)) for i in range(n))
def compare(a,b): 
    need(len(a)==len(b),'frame extent')
    e=[abs(x-y) for x,y in zip(a,b)];return max(e),(sum(x*x for x in e)/len(e))**.5
def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ['candidate','ffmpeg','ffprobe']:
        parser.add_argument('--'+name,required=True,type=Path);parser.add_argument('--'+name+'-sha',required=True)
    parser.add_argument('--fixture-generator',required=True,type=Path)
    a=parser.parse_args();fm,ff,fp,gen=[getattr(a,x).resolve(strict=True) for x in ('candidate','ffmpeg','ffprobe','fixture_generator')]
    hashes={n:sha(p.read_bytes()) for n,p in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp),('fixture_generator',gen)]}
    for n in ('candidate','ffmpeg','ffprobe'):need(hashes[n]==getattr(a,n+'_sha'),'binary hash mismatch: '+n)
    for p in (ff,fp):need(run([p,'-version']).splitlines()[0].startswith((p.name+' version 9.1 ').encode()),'wrong oracle')
    cases=[];neg=[]
    for name,w,h,n in [('static',32,32,2),('translated',64,48,9),('gradient',96,64,17),('motion',128,80,10)]:
        if name=='static':raw=bytes([96])*(w*h*3//2*n)
        elif name in ('translated','motion'):
            raw=b''.join(bytes(48+((x-i)*5+(y-i)*3)%140 for y in range(h) for x in range(w))
                +bytes(80+((x-i)*3+y*2)%100 for y in range(h//2) for x in range(w//2))
                +bytes(90+(x*2-(y-i)*3)%100 for y in range(h//2) for x in range(w//2)) for i in range(n))
        else:raw=rawclip(w,h,n)
        packed=run([fm,'theora-sequence-encode',w,h,n],raw);headers,packets=unpack(packed,n)
        key=[i for i,p in enumerate(packets) if p[0]&0xc0==0];need(key==list(range(0,n,8)) and all(p[0]&0x80==0 for p in packets),'Theora I/P GOP flag')
        og=ogg(headers,packets)
        probe=json.loads(run([fp,'-v','error','-show_entries','packet=pts,flags','-of','json','-f','ogg','-i','pipe:0'],og))['packets']
        need(len(probe)==n and [int(x['pts']) for x in probe]==list(range(n)) and [i for i,p in enumerate(probe) if 'K' in p['flags']]==key,'Theora oracle PTS/key flags')
        expected=run([ff,'-v','error','-threads','1','-c:v','theora','-f','ogg','-i','pipe:0','-frames:v',n,'-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],og)
        native=run([fm,'theora-decode',w,h,n],packed)
        peak,rms=compare(native,expected);qpeak,qrms=compare(raw,expected)
        need(peak==0 and rms==0,f'native/FFmpeg differential {peak} {rms}')
        need(qpeak<=32 and qrms<=5,f'encoder quality {qpeak} {qrms}')
        # Every later key must restart decoding without earlier references.
        for start in range(8,n,8):
            subset=pack(headers,packets[start:])
            got=run([fm,'theora-decode',w,h,n-start],subset)
            need(got==expected[start*w*h*3//2:],'closed GOP native seek restart')
            independent=run([ff,'-v','error','-threads','1','-c:v','theora','-f','ogg','-i','pipe:0','-frames:v',n-start,'-pix_fmt','yuv420p','-f','rawvideo','pipe:1'],ogg(headers,packets[start:]))
            need(independent==got,'closed GOP oracle seek restart')
        cases.append(dict(name=name,w=w,h=h,n=n,inter=n-len(key),closed_restart_count=len(key)-1,bytes=len(expected),peak=peak,rms=rms,quality_peak=qpeak,quality_rms=qrms,sha=sha(expected)))
    for name,w,h,n,data in [('short',32,32,2,bytes(1536)),('odd',31,32,1,bytes(1536)),('excess',32,32,33,bytes(1536*33)),('zero',32,32,0,b'')]:
        run([fm,'theora-sequence-encode',w,h,n],data,False);neg.append(name)
    print(json.dumps(dict(profile='Theora 3.2.1 macroblock-aligned I420 25fps I/P GOP8 q63; reconstructed reference motion search; explicit headers',hashes=hashes,cases=cases,rejected=neg,frames=sum(x['n'] for x in cases),inter=sum(x['inter'] for x in cases),bytes=sum(x['bytes'] for x in cases)),indent=2))
if __name__=='__main__':main()
