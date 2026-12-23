#!/usr/bin/env python3
"""Independent VP9 superframe split differential: real libvpx packets, pinned FFmpeg 9.1 BSF."""
import argparse, hashlib, json, re, struct, subprocess, sys, tempfile
from pathlib import Path

def sha(b): return hashlib.sha256(b).hexdigest()
def need(x,m):
    if not x: raise ValueError(m)
def run(args,data=None):
    p=subprocess.run([str(x) for x in args],input=data,capture_output=True,timeout=90)
    need(p.returncode==0,f'exit {p.returncode}: {p.stderr[:500]!r}')
    return p
def packets(data):
    need(data[:4]==b'DKIF' and data[8:12]==b'VP90','IVF fixture')
    pos=32;rows=[]
    while pos<len(data):
        size,ts=struct.unpack_from('<IQ',data,pos);pos+=12
        need(size>0 and pos+size<=len(data),'IVF packet length')
        rows.append((ts,data[pos:pos+size]));pos+=size
    return data[:32],rows
def ivf(header,rows):
    h=bytearray(header);struct.pack_into('<I',h,24,len(rows))
    return bytes(h)+b''.join(struct.pack('<IQ',len(p),t)+p for t,p in rows)
def indexed(frames,width):
    m=0xc0|((width-1)<<3)|(len(frames)-1)
    return b''.join(frames)+bytes([m])+b''.join(len(p).to_bytes(width,'little') for p in frames)+bytes([m])
def native(cmd,data):
    r=run([cmd,'vp9-superframe-split'],data).stdout
    count,=struct.unpack_from('>I',r);pos=4;rows=[]
    need(1<=count<=8,'native count')
    for _ in range(count):
        pt,n=struct.unpack_from('>qI',r,pos);pos+=12
        need(n>0 and pos+n<=len(r),'native output extent')
        need(pt in (7,-2**63),'native pts sentinel')
        rows.append((pt,n,sha(r[pos:pos+n])));pos+=n
    need(pos==len(r),'native trailing bytes')
    return rows

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
    p.add_argument('--fixture-generator',type=Path,required=True)
    a=p.parse_args();bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
    pins={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,v in pins.items():need(v==getattr(a,n+'_sha'),'binary pin mismatch')
    for n in ('ffmpeg','ffprobe'):need(run([bins[n],'-version']).stdout.decode().startswith(n+' version 9.1 '),'wrong reference')
    fm,ff,fp=(bins[n] for n in ('candidate','ffmpeg','ffprobe'))
    gen=a.fixture_generator.resolve(strict=True);cases=[]
    with tempfile.TemporaryDirectory(prefix='ferrum-vp9-split-') as td:
        root=Path(td);path=root/'test.ivf';w,h,n=64,64,40
        raw=b''.join(bytes(((i*3+j*2+t*5)%180+30 for j in range(h) for i in range(w)))+bytes([120+t%7])*(w*h//4)+bytes([128])*(w*h//4) for t in range(n))
        args=[gen,'-hide_banner','-v','error','-f','rawvideo','-pix_fmt','yuv420p','-s','64x64','-r','25','-i','pipe:0','-c:v','libvpx-vp9','-threads','1']
        keyheader,keys=packets(run(args+['-g','1','-auto-alt-ref','0','-lag-in-frames','0','-deadline','good','-cpu-used','4','-frames:v','8','-f','ivf','pipe:1'],raw).stdout)
        need(len(keys)==8,'key packet fixture count')
        def check(name,header,rows,hidden_expected=False):
            path.write_bytes(ivf(header,rows))
            oracle=run([ff,'-hide_banner','-loglevel','verbose','-debug_ts','-copyts','-i',path,'-map','0:v:0','-c','copy','-bsf:v','vp9_superframe_split','-f','framehash','-hash','sha256','pipe:1'])
            reference=[(int(l.split(',')[-2].strip()),l.split(',')[-1].strip()) for l in oracle.stdout.decode().splitlines() if l and not l.startswith('#')]
            timing=re.findall(r'muxer <- pts:(\S+) pts_time:\S+ dts:(\S+) dts_time:\S+ duration:(\S+) duration_time:\S+ size:(\d+)',oracle.stderr.decode())
            actual=[];times=[];hidden=0
            for ts,data in rows:
                for pt,n,h in native(fm,data):
                    actual.append((n,h));times.append(('NOPTS' if pt==-2**63 else str(ts),str(ts),'1',str(n)));hidden+=pt==-2**63
            need(actual==reference,'payload hash/extent differs')
            need(times==timing,'pre-mux reference timestamp/duration differs')
            need(not hidden_expected or hidden>0,'fixture failed to exercise invisible pictures')
            cases.append({'name':name,'result':'PASS','input_packets':len(rows),'output_packets':len(actual),'hidden':hidden,'bytes':sum(x[0] for x in actual),'fixture_sha256':sha(path.read_bytes()),'payload_sequence_sha256':sha(''.join(x[1] for x in actual).encode())})
        check('ordinary-key-passthrough',keyheader,keys)
        for width,count in ((1,1),(2,2),(3,4),(4,8)):
            frames=[x[1] for x in keys[:count]]
            # keyframes must fit selected width; width1 chooses a small constant key.
            if width==1:
                small=bytes([96])*(w*h)+bytes([128])*(w*h//2)
                kh,ks=packets(run(args+['-g','1','-frames:v','1','-lag-in-frames','0','-f','ivf','pipe:1'],small).stdout)
                frames=[ks[0][1]];need(len(frames[0])<256,'one-byte fixture size')
            check(f'indexed-{count}-width{width}',keyheader,[(7,indexed(frames,width))])
        passargs=args+['-b:v','150k','-g','40','-lag-in-frames','15','-auto-alt-ref','1','-deadline','good','-cpu-used','4','-passlogfile',root/'stats']
        run(passargs+['-pass','1','-f','null','/dev/null'],raw)
        alt_header,alt=packets(run(passargs+['-pass','2','-f','ivf','pipe:1'],raw).stdout)
        check('real-two-pass-altref',alt_header,alt,True)
        # Three profile-specific atomic fail-closed cases; avoid counting nested failures twice.
        for malformed in (bytes([0x82,0xc0,0,0xc0]),bytes([0x82,0xc0,2,0xc0]),bytes([0x82,0x33,0xc0,1,0xc0])):
            q=subprocess.run([str(fm),'vp9-superframe-split'],input=malformed,capture_output=True,timeout=5)
            need(q.returncode!=0 and not q.stdout,'malformed index accepted')
    print(json.dumps({'scope':'VP9 index framing and visibility timing, no entropy or full BSF parity','passed':len(cases),'binaries':pins,'fixture_generator_sha256':sha(gen.read_bytes()),'cases':cases,'rejected':['zero-length','out-of-range','unaccounted-tail']},indent=2))
if __name__=='__main__':
    try:main()
    except (ValueError,OSError,struct.error,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}));sys.exit(1)
