#!/usr/bin/env python3
"""Authored Interplay DPCM packets via forced codec/raw byte transport, no MVE container claim."""
import argparse,random,tempfile,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def packet(anchors,data,serial=0):
    return struct.pack('<HHH',serial,1,(len(anchors)+len(data))*2)+struct.pack('<'+'h'*len(anchors),*anchors)+data

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
    a=p.parse_args()
    fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
    for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
        need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
        if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
    cases=[];rejected=[]
    rate=22050
    for ch in (1,2):
        r=random.Random(92059+ch)
        for tag in ('anchor-only','byte-sweep','isolated-zero-anchor','saturation','max-packet','noise-multi'):
            if tag=='anchor-only': packets=[packet([123,-456][:ch],b'')]
            elif tag=='byte-sweep': packets=[packet([32767,-32768][:ch],bytes(i%256 for i in range(256*ch)))]
            elif tag=='isolated-zero-anchor': packets=[packet([0]*ch,bytes([i]*ch),i) for i in range(256)]
            elif tag=='saturation': packets=[packet([a,-a-1][:ch],bytes([119]*ch+[136]*ch+[137]*ch+[127]*ch)*40,i) for i,a in enumerate((0,32767,-32768))]
            elif tag=='max-packet': packets=[packet([0]*ch,r.randbytes(1024-6-2*ch))]
            else: packets=[packet([r.randrange(-32768,32768) for _ in range(ch)],r.randbytes(ch*r.randrange(1,450)),i) for i in range(8)]
            ref=b'';input_bytes=b''
            for pkt in packets:
                info=json.loads(run([fp,'-v','error','-f','u8','-sample_rate',rate,'-ch_layout','mono' if ch==1 else 'stereo','-show_packets','-show_data','-of','json','pipe:0'],pkt))
                need(len(info['packets'])==1 and hexdump(info['packets'][0]['data'])==pkt,'reference raw transport packet mismatch')
                expected=run([ff,'-v','error','-f','u8','-ar',rate,'-ac',ch,'-c:a','interplay_dpcm','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],pkt)
                need(len(expected)==(len(pkt)-6-ch)*2,'reference PCM extent')
                ref+=expected;input_bytes+=struct.pack('<H',len(pkt))+pkt
            native=run([fm,'interplay-dpcm-decode59',rate,ch,-3],input_bytes)
            need(native==ref,f'native decode mismatch {ch=} {tag=}')
            cases.append(dict(channels=ch,pattern=tag,packets=len(packets),scalar_samples=len(ref)//2,wire_sha=sha(input_bytes),pcm_sha=sha(ref)))
    valid=packet([0],bytes([0]))
    framed=struct.pack('<H',len(valid))+valid
    for label,rr,ch,pts,data in [
        ('empty',rate,1,0,b''),('truncated-prefix',rate,1,0,b'\x08'),
        ('truncated-body',rate,1,0,framed[:-1]),('empty-packet',rate,1,0,b'\0\0'),
        ('short-anchor',rate,1,0,b'\x07\0'+bytes(7)),('short-stereo-anchor',rate,2,0,b'\x09\0'+bytes(9)),
        ('partial-stereo',rate,2,0,b'\x0b\0'+bytes(11)),('packet-oversized',rate,1,0,struct.pack('<H',1025)+bytes(1025)),
        ('fixture-oversized',rate,1,0,b'\0'*65537),('wrong-channels',rate,3,0,framed),
        ('wrong-rate',44100,1,0,framed),('clock-overflow',rate,1,2**63-1,framed),
        ('malformed-trailing',rate,1,0,framed+b'\x01')]:
        q=subprocess.run([fm,'interplay-dpcm-decode59',str(rr),str(ch),str(pts)],input=data,capture_output=True,timeout=60)
        need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append(label)
    print(json.dumps(dict(profile='Interplay DPCM 22050 mono/stereo; anchored packet decode only; pinned forced raw oracle (not MVE demux)',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
