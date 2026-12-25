#!/usr/bin/env python3
"""All low exponent anchors 0–24, native WavPack IEEE bit decode vs FFmpeg9.1."""
import argparse,struct,random,json,subprocess,tempfile
from pathlib import Path
from check_pcm_wire13 import digest,run
from check_wavpack24_37 import blocks
from check_wavpack32_43 import extension_crc_offset

def float_info(q):
    p=32
    while p<len(q):
        tag=q[p];size=q[p+1];p+=2
        if tag&128:size+=q[p]<<8|q[p+1]<<16;p+=2
        n=size*2-int(bool(tag&64))
        if tag&31==8:assert n==4;return q[p:p+4]
        p+=size*2
    raise ValueError('missing FloatInfo')

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for key in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+key,type=Path,required=True);p.add_argument('--'+key+'-sha',required=True)
    o=p.parse_args();fm,ff,fp=(getattr(o,k).resolve() for k in ('candidate','ffmpeg','ffprobe'))
    for k,b in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]:
        assert digest(b.read_bytes())==getattr(o,k+'_sha')
        if k!='candidate':assert run([b,'-version']).startswith((k+' version 9.1 ').encode())
    cases=[];rejected=[]
    with tempfile.TemporaryDirectory() as td:
        ref=Path(td)/'ref.wv';n=993
        for rate in (44100,48000):
            for ch,layout in [(1,'mono'),(2,'stereo'),(3,'3.0'),(4,'quad'),(5,'5.0'),(6,'5.1'),(7,'6.1'),(8,'7.1')]:
                for anchor in range(25):
                    rng=random.Random(48+rate+ch+anchor);vals=[(rng.getrandbits(32)&0x807fffff)|(rng.randrange(anchor+1)<<23) for _ in range(n*ch)]
                    # Force each channel to visit its highest exponent and low
                    # boundaries, including signed zero and tiny subnormals.
                    for c in range(ch):
                        vals[c]=(anchor<<23)|0x12345|(0x80000000 if c%2 else 0)
                        vals[ch+c]=[0,0x80000000,1,0x80000001][c%4]
                        vals[2*ch+c]=0x007fffff|(0x80000000 if c%2 else 0)
                    raw=struct.pack('<'+'I'*len(vals),*vals)
                    run([ff,'-v','error','-y','-f','f32le','-ar',rate,'-channel_layout',layout,'-i','pipe:','-c:a','wavpack',ref],raw)
                    rows=blocks(ref.read_bytes());assert all(k==n for k,_ in rows)
                    wire=b''.join(q for _,q in rows);info=[float_info(q) for _,q in rows]
                    assert all(x[2]<=24 for x in info),(rate,ch,anchor,[x.hex() for x in info])
                    actual=run([fm,'wavpackf32-decode',rate,ch,-17],wire);truth=run([ff,'-v','error','-i',ref,'-f','f32le','pipe:']);assert actual==truth==raw,(rate,ch,anchor)
                    cases.append(dict(rate=rate,layout=layout,anchor=anchor,frames=n,metadata=[x.hex() for x in info],sha=digest(actual)))
                    if anchor in (0,1,2,12,24):
                        bad=[('primary_crc',wire[:28]+bytes([wire[28]^1])+wire[29:]),('truncated',wire[:-1])];off=0
                        for member_no,(_,member) in enumerate(rows):
                            ext=extension_crc_offset(member)
                            if ext is not None:
                                at=off+ext;bad.append((f'extension_crc_{member_no}',wire[:at]+bytes([wire[at]^1])+wire[at+1:]))
                            off+=len(member)
                        for label,q in bad:
                            proc=subprocess.run([fm,'wavpackf32-decode',str(rate),str(ch),'0'],input=q,capture_output=True,timeout=60);assert proc.returncode and not proc.stdout,(rate,ch,anchor,label);rejected.append([rate,ch,anchor,label])
    print(json.dumps(dict(profile='foreign WavPack FLOAT_DATA low exponent anchors 0–24, primary/extension CRC',cases=cases,rejected=rejected,candidate=o.candidate_sha,ffmpeg=o.ffmpeg_sha,ffprobe=o.ffprobe_sha),indent=2))
if __name__=='__main__':main()
