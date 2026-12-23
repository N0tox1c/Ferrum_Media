#!/usr/bin/env python3
"""Aligned independent full-rate E-AC-3 parser differential on real FFmpeg9.1 packets."""
import argparse, hashlib, json, math, struct, subprocess, sys, tempfile
from fractions import Fraction
from pathlib import Path
def sha(x):return hashlib.sha256(x).hexdigest()
def need(x,m):
    if not x:raise ValueError(m)
def run(args,data=None):
    p=subprocess.run([str(x) for x in args],input=data,capture_output=True,timeout=60)
    need(p.returncode==0,f'exit {p.returncode}: {p.stderr[:500]!r}')
    return p.stdout
def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
    a=p.parse_args();bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
    pins={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,v in pins.items():need(v==getattr(a,n+'_sha'),'binary pin mismatch')
    for n in ('ffmpeg','ffprobe'):need(run([bins[n],'-version']).decode().startswith(n+' version 9.1 '),'wrong reference')
    fm,ff,fp=(bins[n] for n in ('candidate','ffmpeg','ffprobe'));cases=[]
    with tempfile.TemporaryDirectory(prefix='ferrum-eac3-parser-') as td:
        path=Path(td)/'sample.eac3'
        for rate,ch,br in [(48000,1,96),(48000,2,384),(44100,2,192),(32000,1,128),(32000,6,448),(44100,6,640)]:
            pcm=b''.join(struct.pack('<h',round(13000*math.sin(i*(0.02+0.013*c)))) for i in range(1536*9) for c in range(ch))
            data=run([ff,'-v','error','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:0','-c:a','eac3','-b:a',str(br)+'k','-f','eac3','pipe:1'],pcm)
            path.write_bytes(data)
            info=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_data_hash','SHA256','-of','json',path]))
            s=info['streams'][0];need((s['codec_name'],int(s['sample_rate']),s['channels'])==('eac3',rate,ch),'oracle stream')
            tb=Fraction(s['time_base']);expected=[];pts=0
            decoded=json.loads(run([fp,'-v','error','-show_frames','-show_entries','frame=pkt_pos,nb_samples','-of','json',path]))['frames']
            need(len(decoded)==len(info['packets']),'oracle frame/packet count')
            for q,frame in zip(info['packets'],decoded):
                n=int(q['size']);off=int(q['pos']);samples=int(frame['nb_samples']);need(int(frame['pkt_pos'])==off,'oracle frame packet position')
                # FFprobe raw demux clock can round 44.1kHz frame duration by
                # up to one tick. Get actual coded sample count from its
                # separately decoded frame, and validate duration rounding.
                expect_duration=Fraction(samples,rate)
                need(samples in (256,512,768,1536),'reference coded block count')
                need(abs(Fraction(int(q['duration']))*tb-expect_duration)<=tb,'oracle packet duration rounding')
                expected.append((off,n,rate,ch,samples,pts,q['data_hash'].split(':')[1]));pts+=samples
            need(len(expected)>=5 and sum(r[1] for r in expected)==len(data),'oracle packet coverage')
            for chunk in (1,2,5,6,17,257,4096,65536):
                transcript=run([fm,'eac3-parse',chunk],data);actual=[];i=0
                while i<len(transcript):
                    off,n,r,c,d,t=struct.unpack_from('>QIIHHq',transcript,i);i+=28
                    need(n>0 and i+n<=len(transcript),'transcript frame extent')
                    payload=transcript[i:i+n];i+=n;need(payload==data[off:off+n],'payload differs')
                    actual.append((off,n,r,c,d,t,sha(payload)))
                need(actual==expected,f'reference framing/timing mismatch chunk={chunk}')
            cases.append({'name':f'eac3:{rate}:{ch}:{br}','result':'PASS','rate':rate,'channels':ch,'packets':len(expected),'sample_ticks':pts,'bytes':len(data),'fixture_sha256':sha(data),'chunks':[1,2,5,6,17,257,4096,65536]})
        rejects=[]
        for name,b in [('truncated',data[:-1]),('bad-sync',b'x'+data[1:]),('unsupported-dependent',data[:2]+bytes([data[2]|0x40])+data[3:])]:
            q=subprocess.run([str(fm),'eac3-parse','1'],input=b,capture_output=True,timeout=5)
            need(q.returncode!=0 and not q.stdout,f'{name} returned data');rejects.append(name)
    print(json.dumps({'scope':'E-AC-3 full-rate independent syncframe framing only, no CRC or payload decode','passed':len(cases),'binaries':pins,'cases':cases,'rejected':rejects},indent=2))
if __name__=='__main__':
    try:main()
    except (ValueError,OSError,KeyError,struct.error,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}));sys.exit(1)
