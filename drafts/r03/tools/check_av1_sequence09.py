#!/usr/bin/env python3
"""Low-delay Main, 25-fps bounded AV1 encode compared with pinned FFmpeg9.1/libdav1d."""
import argparse,hashlib,json,math,subprocess,sys,tempfile
from pathlib import Path

def need(ok,msg):
    if not ok: raise ValueError(msg)

def sha(b): return hashlib.sha256(b).hexdigest()

def run(args,data=None,success=True):
    p=subprocess.run(list(map(str,args)),input=data,capture_output=True,timeout=240)
    if success: need(p.returncode==0,f'command rc {p.returncode}: {p.stderr[:500]!r}')
    else: need(p.returncode!=0 and not p.stdout,'expected rejection without output')
    return p.stdout

def frame(w,h,t):
    # Distinct bounded planes and a moving stripe, with temporal continuity.
    return b''.join(bytes(lo+((x*dx+y*dy+2*t+(16 if (x-t)%17<3 else 0))%span)
                           for y in range(ph) for x in range(pw))
        for pw,ph,lo,span,dx,dy in [(w,h,16,200,2,3),(w//2,h//2,16,210,4,1),(w//2,h//2,16,210,1,5)])
def inspect(data):
    off=0; seq=0
    while off<len(data):
        h=data[off];off+=1;need(not(h&0x85) and h&2,'invalid OBU framing')
        t=(h>>3)&15;n=0
        for i in range(8):
            need(off<len(data),'truncated OBU length')
            x=data[off];off+=1;n|=(x&127)<<(7*i)
            if x<128:break
        else: raise ValueError('bad OBU length')
        need(off+n<=len(data),'truncated OBU')
        if t==1:
            need(n and data[off]>>3==0,'expected Main sequence, still_picture=0, reduced=0')
            seq+=1
        off+=n
    need(seq>0,'missing AV1 sequence header')
    return seq

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
    a=p.parse_args();bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
    pins={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,v in pins.items():
        need(v==getattr(a,n+'_sha'),'binary pin mismatch '+n)
        if n!='candidate':need(run([bins[n],'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference version')
    fm,ff,fp=(bins[n] for n in ('candidate','ffmpeg','ffprobe'))
    cases=[]
    with tempfile.TemporaryDirectory(prefix='r03-av1seq09-') as td:
        path=Path(td)/'sequence.obu'
        for w,h,count in [(16,16,32),(34,18,6),(96,64,12),(320,240,4)]:
            raw=b''.join(frame(w,h,t) for t in range(count))
            encoded=run([fm,'av1-sequence-encode',w,h,count],raw)
            seq=inspect(encoded);path.write_bytes(encoded)
            d=json.loads(run([fp,'-v','error','-f','obu','-count_packets','-show_streams','-show_frames',
                              '-show_entries','stream=codec_name,profile,width,height,pix_fmt,color_range,nb_read_packets:frame=key_frame,pict_type,width,height',
                              '-of','json',path]))
            s,=d['streams']
            need((s['codec_name'],s['profile'],s['width'],s['height'],s['pix_fmt'],s['color_range'],int(s['nb_read_packets']))==
                 ('av1','Main',w,h,'yuv420p','tv',count),'probe stream/packet count mismatch')
            frames=d['frames'];need(len(frames)==count and all(x['width']==w and x['height']==h for x in frames),'probe frame shape/count')
            keys=sum(x['key_frame'] for x in frames);inter=sum(x['pict_type']=='P' for x in frames)
            need(frames[0]['key_frame']==1 and keys>0 and inter>0,'expected true inter pictures and initial key')
            dec=run([ff,'-nostdin','-v','error','-xerror','-f','obu','-c:v','libdav1d','-threads','1','-i',path,
                     '-map','0:v:0','-c:v','rawvideo','-threads','1','-pix_fmt','yuv420p','-f','rawvideo','pipe:1'])
            need(len(dec)==len(raw),'decoded frame count mismatch')
            diff=[x-y for x,y in zip(raw,dec)];peak=max(map(abs,diff));rms=math.sqrt(sum(v*v for v in diff)/len(diff))
            need(peak<=50 and rms<=8.0,f'fixture distortion {peak}/{rms}')
            cases.append({'result':'PASS','shape':[w,h],'frames':count,'key_frames':keys,'inter_frames':inter,
                          'sequence_headers':seq,'sample_values':len(raw),'peak':peak,'rms':rms,'coded_bytes':len(encoded),
                          'source_sha256':sha(raw),'coded_sha256':sha(encoded),'decoded_sha256':sha(dec)})
        for tag,w,h,count,raw in [('odd',17,16,2,bytes(2*(17*16+2*9*8))),('frame-cap',16,16,33,bytes(16*16*3*33//2)),
                                   ('extent',16,16,2,bytes(3)),('geometry-cap',322,16,1,bytes(322*16*3//2))]:
            run([fm,'av1-sequence-encode',w,h,count],raw,success=False);cases.append({'result':'PASS','reject':tag})
    print(json.dumps({'profile':'AV1 Main bounded low-delay 25-fps sequence encoder','passed':len(cases),'binaries':pins,'cases':cases},indent=2))
if __name__=='__main__':
    try: main()
    except (OSError,ValueError,KeyError,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}));sys.exit(1)
