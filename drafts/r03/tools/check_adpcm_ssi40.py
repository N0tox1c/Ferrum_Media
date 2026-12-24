#!/usr/bin/env python3
"""Native persistent SSI ADPCM encoder vs pinned FFmpeg9.1 decoder; no mux required."""
import argparse,json,math,struct,subprocess
from pathlib import Path
from check_pcm_wire13 import digest,run

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for key in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+key,type=Path,required=True);p.add_argument('--'+key+'-sha',required=True)
    o=p.parse_args();fm,ff,fp=(getattr(o,k).resolve() for k in ('candidate','ffmpeg','ffprobe'))
    for k,b in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]:
        assert digest(b.read_bytes())==getattr(o,k+'_sha')
        if k!='candidate':assert run([b,'-version']).startswith((k+' version 9.1 ').encode())
    cases=[];rejected=[]
    for rate in (8000,22050,44100,48000):
        for ch in (1,2):
            for pat in ('silence','tone','chirp'):
                pcm=[int((0 if pat=='silence' else 12000*math.sin(2*math.pi*(i*(330+c*137)/rate+(i*i*0.000002 if pat=='chirp' else 0))))) for i in range(2048//ch) for c in range(ch)]
                raw=struct.pack('<'+'h'*len(pcm),*pcm);q=run([fm,'encode','adpcm_ima_ssi',rate,ch],raw);assert len(q)==1024
                assert q==run([fm,'encode','adpcm_ima_ssi',rate,ch],raw)
                layout='mono' if ch==1 else 'stereo'
                info=json.loads(run([fp,'-v','error','-f','s16le','-sample_rate',rate,'-ch_layout',layout,'-show_packets','-show_entries','packet=size','-of','json','pipe:'],q));assert sum(int(x['size']) for x in info['packets'])==len(q)
                truth=run([ff,'-v','error','-f','s16le','-ar',rate,'-ac',ch,'-c:a','adpcm_ima_ssi','-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:'],q)
                actual=run([fm,'decode','adpcm_ima_ssi',rate,ch],q);assert actual==truth and len(actual)==len(raw),(rate,ch,pat)
                vals=struct.unpack('<'+'h'*len(pcm),actual);rms=math.sqrt(sum((a-b)**2 for a,b in zip(pcm,vals))/len(vals));assert rms<1000,(rate,ch,pat,rms)
                if pat=='silence':assert rms==0
                cases.append(dict(rate=rate,channels=ch,pattern=pat,frames=2048//ch,bytes=len(q),pcm_sha=digest(actual),rms=rms))
            for label,c,r,data in [('empty',ch,rate,b''),('partial',ch,rate,b'\0'),('oversized',ch,rate,bytes(4100)),('unsupported_rate',ch,16000,bytes(16)),('unsupported_channels',3,rate,bytes(24))]+([('odd_mono_sample',1,rate,bytes(6))] if ch==1 else []):
                proc=subprocess.run([fm,'encode','adpcm_ima_ssi',str(r),str(c)],input=data,capture_output=True,timeout=30);assert proc.returncode and not proc.stdout,(rate,ch,label);rejected.append([rate,ch,label])
    print(json.dumps(dict(profile='SSI zero-initialized persistent 4-bit packed native E',cases=cases,rejected=rejected,candidate=o.candidate_sha,ffmpeg=o.ffmpeg_sha,ffprobe=o.ffprobe_sha),indent=2))
if __name__=='__main__':main()
