#!/usr/bin/env python3
"""Canonical full-group THP/THP_LE elementary ADPCM against FFmpeg9.1."""
import argparse,json,struct,random,subprocess
from pathlib import Path
from check_pcm_wire13 import digest,run

def packet(e,ch,n,pat,seed):
    rng=random.Random(seed);co=[];hist=[];lanes=[]
    for c in range(ch):
        if pat=='mixed':
            co.extend(rng.randrange(-4096,4097) for _ in range(16));hist.extend(rng.randrange(-32768,32768) for _ in range(2));lanes.append(b''.join(bytes([rng.randrange(8)*16+rng.randrange(13)])+rng.randbytes(7) for _ in range(n)))
        elif pat=='saturation':
            co.extend([4096,4096]*8);hist.extend([32767,32767] if c==0 else [-32768,-32768]);lanes.append(b''.join(bytes([(i%8)*16+12])+bytes([0x77 if c==0 else 0x88])*7 for i in range(n)))
        else:
            co.extend([0]*16);hist.extend([0,0]);lanes.append(b''.join(bytes([(i%8)*16+i%13,0x12,0x34,0x56,0x78,0x9a,0xbc,0xde]) for i in range(n)))
    return struct.pack(e+'II',8*n,14*n)+struct.pack(e+'h'*len(co),*co)+struct.pack(e+'h'*len(hist),*hist)+b''.join(lanes)

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for key in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+key,type=Path,required=True);p.add_argument('--'+key+'-sha',required=True)
    o=p.parse_args();fm,ff,fp=(getattr(o,k).resolve() for k in ('candidate','ffmpeg','ffprobe'))
    for k,b in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]:
        assert digest(b.read_bytes())==getattr(o,k+'_sha')
        if k!='candidate':assert run([b,'-version']).startswith((k+' version 9.1 ').encode())
    cases=[];rejected=[]
    for codec,e in [('adpcm_thp','>'),('adpcm_thp_le','<')]:
        for rate in (32000,44100,48000):
            for ch in (1,2):
                for n in (1,8,31):
                    for pat in ('mixed','saturation','zero_prediction'):
                        q=packet(e,ch,n,pat,41+n+ch+rate)
                        layout='mono' if ch==1 else 'stereo'
                        info=json.loads(run([fp,'-v','error','-f','s16le','-sample_rate',rate,'-ch_layout',layout,'-show_packets','-show_entries','packet=size','-of','json','pipe:'],q))
                        assert [int(x['size']) for x in info['packets']]==[len(q)],(codec,rate,ch,n)
                        truth=run([ff,'-v','error','-f','s16le','-ar',rate,'-ac',ch,'-c:a',codec,'-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:'],q)
                        actual=run([fm,'decode',codec,rate,ch],q);assert actual==truth and len(actual)==14*n*ch*2,(codec,rate,ch,n,pat)
                        cases.append(dict(codec=codec,rate=rate,channels=ch,groups=n,frames=n*14,pattern=pat,pcm_sha=digest(actual)))
                q=packet(e,ch,1,'zero_prediction',42);head=8+36*ch
                for label,r,c,mut in [('truncated',rate,ch,q[:-1]),('wrong_lane_size',rate,ch,struct.pack(e+'I',9)+q[4:]),('wrong_samples',rate,ch,q[:4]+struct.pack(e+'I',13)+q[8:]),('bad_predictor',rate,ch,q[:head]+b'\x80'+q[head+1:]),('bad_scale',rate,ch,q[:head]+b'\x0f'+q[head+1:]),('coeff_bound',rate,ch,q[:8]+struct.pack(e+'h',4097)+q[10:]),('unsupported_rate',22050,ch,q),('unsupported_channels',rate,3,q),('coded_cap',rate,ch,bytes(4097))]:
                    proc=subprocess.run([fm,'decode',codec,str(r),str(c)],input=mut,capture_output=True,timeout=30);assert proc.returncode and not proc.stdout,(codec,rate,ch,label);rejected.append([codec,rate,ch,label])
    print(json.dumps(dict(profile='THP BE/LE full independent 14-sample groups',cases=cases,rejected=rejected,candidate=o.candidate_sha,ffmpeg=o.ffmpeg_sha,ffprobe=o.ffprobe_sha),indent=2))
if __name__=='__main__':main()
