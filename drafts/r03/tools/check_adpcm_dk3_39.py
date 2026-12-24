#!/usr/bin/env python3
"""Synthetic canonical DK3 stereo blocks via FFmpeg9.1 WAV test transport only."""
import argparse,json,struct,random,subprocess
from pathlib import Path
from check_pcm_wire13 import digest,run

def wav(q,rate):
    fmt=struct.pack('<HHIIHHH',0x62,2,rate,rate,len(q),4,0)
    data=b'WAVEfmt '+struct.pack('<I',len(fmt))+fmt+b'data'+struct.pack('<I',len(q))+q+(b'\0' if len(q)%2 else b'')
    return b'RIFF'+struct.pack('<I',len(data))+data

def packet(rate,s,d,si,di,body):
    return struct.pack('<HH6xhhBB',0,rate,s,d,si,di)+body

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for key in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+key,type=Path,required=True);p.add_argument('--'+key+'-sha',required=True)
    o=p.parse_args();fm,ff,fp=(getattr(o,k).resolve() for k in ('candidate','ffmpeg','ffprobe'))
    for k,b in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]:
        assert digest(b.read_bytes())==getattr(o,k+'_sha')
        if k!='candidate':assert run([b,'-version']).startswith((k+' version 9.1 ').encode())
    cases=[];rejected=[]
    for rate in (8000,22050,44100):
        for n in (3,96,1008):
            for pat,s,d,si,di,body in [('ramp',1000,-100,0,0,bytes(i%256 for i in range(n))),('random',-12345,23456,51,39,random.Random(39+n+rate).randbytes(n)),('positive_saturation',32767,32767,88,88,b'\x77'*n),('negative_saturation',-32768,-32768,88,88,b'\xff'*n)]:
                q=packet(rate,s,d,si,di,body);container=wav(q,rate)
                info=json.loads(run([fp,'-v','error','-f','wav','-show_packets','-show_entries','packet=size','-of','json','pipe:'],container))
                assert [int(x['size']) for x in info['packets']]==[len(q)],(rate,n,pat)
                expected=run([ff,'-v','error','-f','wav','-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:'],container)
                actual=run([fm,'decode','adpcm_ima_dk3',rate,2],q)
                assert actual==expected and len(actual)==n//3*16,(rate,n,pat)
                cases.append(dict(rate=rate,body=n,pattern=pat,frames=n//3*4,pcm_sha=digest(actual)))
        valid=packet(rate,0,0,0,0,b'\x12'*3)
        rejects=[('partial_group',2,rate,valid[:-1]),('empty_payload',2,rate,valid[:16]),('bad_sum_index',2,rate,valid[:14]+b'\x59'+valid[15:]),('bad_diff_index',2,rate,valid[:15]+b'\x59'+valid[16:]),('noncanonical_header',2,rate,b'\x01'+valid[1:]),('wrong_header_rate',2,rate,valid[:2]+b'\x01\x00'+valid[4:]),('mono',1,rate,valid),('oversize_decoded',2,rate,packet(rate,0,0,0,0,bytes(3075))),('unsupported_rate',2,16000,packet(16000,0,0,0,0,bytes(3)))]
        for name,ch,r,b in rejects:
            proc=subprocess.run([fm,'decode','adpcm_ima_dk3',str(r),str(ch)],input=b,capture_output=True,timeout=30);assert proc.returncode and not proc.stdout,(rate,name);rejected.append([rate,name])
    print(json.dumps(dict(profile='canonical DK3 stereo sum/difference groups',cases=cases,rejected=rejected,candidate=o.candidate_sha,ffmpeg=o.ffmpeg_sha,ffprobe=o.ffprobe_sha),indent=2))
if __name__=='__main__':main()
