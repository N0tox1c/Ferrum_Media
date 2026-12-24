#!/usr/bin/env python3
"""EA EACS anchored + SEAD zero-start native decode against pinned FFmpeg9.1."""
import argparse,json,struct,random,subprocess
from pathlib import Path
from check_pcm_wire13 import digest,run

def packet(codec,ch,body,pattern):
    if codec.endswith('sead'):return body
    ix,pred={'ramp':([0,31],[0,100]),'mixed':([40,50],[1234,-2345]),'positive':([88,88],[32767,-32768]),'negative':([88,88],[-32768,32767])}[pattern]
    return struct.pack('<'+'I'*(1+ch),len(body)*2//ch,*ix[:ch])+struct.pack('<'+'i'*ch,*pred[:ch])+body

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for key in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+key,type=Path,required=True);p.add_argument('--'+key+'-sha',required=True)
    o=p.parse_args();fm,ff,fp=(getattr(o,k).resolve() for k in ('candidate','ffmpeg','ffprobe'))
    for k,b in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]:
        assert digest(b.read_bytes())==getattr(o,k+'_sha')
        if k!='candidate':assert run([b,'-version']).startswith((k+' version 9.1 ').encode())
    cases=[];rejected=[]
    for codec in ('adpcm_ima_ea_eacs','adpcm_ima_ea_sead'):
        for rate in (8000,22050,44100,48000):
            for ch in (1,2):
                for n in (4,64,256):
                    for pat,body in [('ramp',bytes(i%256 for i in range(n))),('mixed',random.Random(42+n+rate+ch).randbytes(n)),('positive',b'\x77'*n),('negative',b'\xff'*n)]:
                        q=packet(codec,ch,body,pat);layout='mono' if ch==1 else 'stereo'
                        info=json.loads(run([fp,'-v','error','-f','s16le','-sample_rate',rate,'-ch_layout',layout,'-show_packets','-show_entries','packet=size','-of','json','pipe:'],q));assert [int(x['size']) for x in info['packets']]==[len(q)],(codec,rate,ch,n)
                        truth=run([ff,'-v','error','-f','s16le','-ar',rate,'-ac',ch,'-c:a',codec,'-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:'],q)
                        actual=run([fm,'decode',codec,rate,ch],q);assert actual==truth and len(actual)==4*n,(codec,rate,ch,n,pat)
                        cases.append(dict(codec=codec,rate=rate,channels=ch,body=n,pattern=pat,frames=n*2//ch,pcm_sha=digest(actual)))
                q=packet(codec,ch,bytes(4),'ramp');bad=[('empty',rate,ch,b''),('pcm_cap',rate,ch,packet(codec,ch,bytes(1025),'ramp')),('unsupported_rate',16000,ch,q),('unsupported_channels',rate,3,q)]
                if codec.endswith('eacs'):bad += [('missing_payload',rate,ch,q[:4+8*ch]),('count',rate,ch,struct.pack('<I',1)+q[4:]),('index',rate,ch,q[:4]+struct.pack('<I',89)+q[8:]),('predictor',rate,ch,q[:4+4*ch]+struct.pack('<i',32768)+q[8+4*ch:])]
                for label,r,c,mut in bad:
                    proc=subprocess.run([fm,'decode',codec,str(r),str(c)],input=mut,capture_output=True,timeout=30);assert proc.returncode and not proc.stdout,(codec,rate,ch,label);rejected.append([codec,rate,ch,label])
    print(json.dumps(dict(profile='EA EACS anchored and SEAD zero-start/persistent ADPCM',cases=cases,rejected=rejected,candidate=o.candidate_sha,ffmpeg=o.ffmpeg_sha,ffprobe=o.ffprobe_sha),indent=2))
if __name__=='__main__':main()
