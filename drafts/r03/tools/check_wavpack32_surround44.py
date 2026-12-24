#!/usr/bin/env python3
"""WavPack full signed PCM32 canonical surround v4 member sets vs pinned FFmpeg9.1."""
import argparse,struct,random,json,subprocess,tempfile
from pathlib import Path
from check_pcm_wire13 import digest,run
from check_wavpack24_37 import blocks

def extension_crc_offset(q):
    p=32
    while p<len(q):
        tag=q[p];size=q[p+1];p+=2
        if tag&128:size+=q[p]<<8|q[p+1]<<16;p+=2
        size*=2
        if p+size>len(q):raise ValueError('bad metadata extent')
        if tag&0x1f==12 and size>=4:return p
        p+=size
    return None

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for key in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+key,type=Path,required=True);p.add_argument('--'+key+'-sha',required=True)
    o=p.parse_args();fm,ff,fp=(getattr(o,k).resolve() for k in ('candidate','ffmpeg','ffprobe'))
    for k,b in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]:
        assert digest(b.read_bytes())==getattr(o,k+'_sha')
        if k!='candidate':assert run([b,'-version']).startswith((k+' version 9.1 ').encode())
    cases=[];rejected=[]
    with tempfile.TemporaryDirectory() as td:
        ref=Path(td)/'ref.wv';native=Path(td)/'native.wv';n=993
        for rate in (44100,48000):
            for ch,layout in [(3,'3.0'),(4,'quad'),(5,'5.0'),(6,'5.1')]:
                for pattern in ('random','zeros','ones','low','extreme','silence','dups'):
                    rng=random.Random(43+rate+ch);vals=[rng.randint(-2**31,2**31-1) for _ in range(n*ch)]
                    if pattern=='zeros':vals=[v&~255 for v in vals]
                    if pattern=='ones':vals=[v|255 for v in vals]
                    if pattern=='low':vals=[v>>12 for v in vals]
                    if pattern=='extreme':vals=([-2**31,2**31-1,0,1,-1]*((n*ch+4)//5))[:n*ch]
                    if pattern=='silence':vals=[0]*len(vals)
                    if pattern=='dups':vals=[(v&~255)|(255 if v&256 else 0)for v in vals]
                    raw=struct.pack('<'+'i'*len(vals),*vals)
                    run([ff,'-v','error','-y','-f','s32le','-ar',rate,'-channel_layout',layout,'-i','pipe:','-c:a','wavpack','-bits_per_raw_sample','32',ref],raw)
                    rows=blocks(ref.read_bytes());assert len(rows)>1 and all(k==n for k,_ in rows),(rate,ch,pattern,[k for k,_ in rows])
                    wire=b''.join(q for _,q in rows);assert run([fm,'wavpack32-decode',rate,ch,-17],wire)==raw,(rate,ch,pattern,'D')
                    coded=run([fm,'wavpack32-encode',rate,ch,-17],raw);native.write_bytes(coded)
                    assert run([fm,'wavpack32-decode',rate,ch,-17],coded)==raw,(rate,ch,pattern,'roundtrip')
                    stream=json.loads(run([fp,'-v','error','-show_streams','-of','json',native]))['streams'][0]
                    assert stream['channel_layout']==layout and int(stream['sample_rate'])==rate and int(stream['bits_per_raw_sample'])==32
                    assert run([ff,'-v','error','-i',native,'-f','s32le','pipe:'])==raw,(rate,ch,pattern,'E')
                    cases.append(dict(rate=rate,layout=layout,pattern=pattern,frames=n,sha=digest(raw)))
                    bad=[('index_overflow',wire[:16]+bytes([255])*4+wire[20:]),('bad_total',wire[:12]+bytes([1,0,0,0])+wire[16:]),('truncated',wire[:-1]),('extra_block',wire+wire),('main_crc',wire[:28]+bytes([wire[28]^1])+wire[29:])]
                    # Validate failure in a genuinely noninitial member, not only the first.
                    member0=len(rows[0][1]);last=sum(len(q) for _,q in rows[:-1]);
                    bad.extend([('member_index_mismatch',wire[:member0+16]+struct.pack('<I',1)+wire[member0+20:]),('last_member_crc',wire[:last+28]+bytes([wire[last+28]^1])+wire[last+29:]),('noncanonical_mask',coded[:35]+bytes([coded[35]^0x40])+coded[36:])])
                    offset=0
                    for member_no,(_,member) in enumerate(blocks(coded)):
                        ext=extension_crc_offset(member)
                        if ext is not None:
                            at=offset+ext;bad.append((f'extension_crc_member_{member_no}',coded[:at]+bytes([coded[at]^1])+coded[at+1:]))
                        offset+=len(member)
                    for label,b in bad:
                        r=subprocess.run([fm,'wavpack32-decode',str(rate),str(ch),'0'],input=b,capture_output=True,timeout=60);assert r.returncode and not r.stdout,(rate,ch,pattern,label);rejected.append([rate,ch,pattern,label])
                for label,action,r,c,b in [('wrong_depth','wavpack24-decode',rate,ch,coded),('unsupported_rate','wavpack32-decode',32000,ch,coded),('unsupported_channels','wavpack32-encode',rate,9,bytes(36)),('partial_pcm','wavpack32-encode',rate,ch,raw[:-1])]:
                    proc=subprocess.run([fm,action,str(r),str(c),'0'],input=b,capture_output=True,timeout=60);assert proc.returncode and not proc.stdout,(rate,ch,label);rejected.append([rate,ch,label])
    print(json.dumps(dict(profile='full S32LE canonical 3.0/quad/5.0-back/5.1-back WavPack member sets',cases=cases,rejected=rejected,candidate=o.candidate_sha,ffmpeg=o.ffmpeg_sha,ffprobe=o.ffprobe_sha),indent=2))
if __name__=='__main__':main()
