#!/usr/bin/env python3
"""AAC-LC low-rate expansion through FFmpeg9.1 decode and native crossread."""
import argparse, json, math, struct, random, subprocess, sys
from pathlib import Path
from check_aac_encode10 import sha,need,run,packetize,metric

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+n,type=Path,required=True)
        p.add_argument('--'+n+'-sha',required=True)
    a=p.parse_args()
    fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
    for n,t in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]:
        need(sha(t.read_bytes())==getattr(a,n+'_sha'),'binary pin mismatch')
        if n!='candidate':need(run([t,'-version']).startswith((n+' version 9.1 ').encode()),'wrong oracle version')
    cases=[];rejected=[]
    for rate in (7350,8000,11025,12000,16000,22050,24000):
        for ch in (1,2):
            for pattern in ('calibration','gated','noise'):
                n=6;origin=-93
                # Nonmusical calibration oscillation (distinct lane frequencies).
                rng=random.Random(54000+rate+ch)
                samples=[.2*math.sin(2*math.pi*(337+c*211)*i/rate)*(0 if pattern=='gated' and 2048<=i<3072 else 1)
                         for i in range(n*1024) for c in range(ch)]
                if pattern=='noise': samples=[.2*(2*rng.random()-1) for _ in samples]
                pcm=struct.pack('<'+'f'*len(samples),*samples)
                data=run([fm,'aac-sequence-encode',rate,ch,origin],pcm)
                asc,rows,adts=packetize(data,rate,ch,origin,n)
                ref=run([ff,'-v','error','-f','aac','-i','pipe:','-c:a','pcm_f32le','-f','f32le','pipe:'],adts)
                native=run([fm,'audio-sequence-decode','aac',rate,ch],data)
                quality=metric(pcm,ref[1024*ch*4:]);cross=metric(ref,native)
                row=dict(rate=rate,channels=ch,pattern=pattern,quality=quality,crossread=cross,packet_sha=sha(data))
                print(json.dumps(row),file=sys.stderr)
                need(quality['snr_db']>=22 and quality['peak_abs']<=.12,'source quality')
                need(cross['snr_db']>=75 and cross['peak_abs']<=.001,'native oracle')
                cases.append(row)
    for reason,r,c,data in [('bad_rate',7351,1,bytes(4096)),('bad_channels',8000,3,bytes(12288)),('partial',11025,2,bytes(8191)),('nan',12000,1,struct.pack('<f',float('nan'))+bytes(4092)),('overrun',24000,1,struct.pack('<f',2.)+bytes(4092))]:
        proc=subprocess.run([str(fm),'aac-sequence-encode',str(r),str(c),'0'],input=data,capture_output=True,timeout=60)
        need(proc.returncode and not proc.stdout,reason);rejected.append(reason)
    print(json.dumps(dict(profile='AAC-LC 7.35/8/11.025/12/16/22.05/24 kHz mono/stereo, 256 kbit/s/channel target',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected)))
if __name__=='__main__':main()
