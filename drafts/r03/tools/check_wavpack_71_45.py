#!/usr/bin/env python3
"""WavPack canonical 6.1 and 7.1 PCM16/24/32 D/E vs FFmpeg9.1."""
import argparse,struct,random,json,subprocess,tempfile
from pathlib import Path
from check_pcm_wire13 import digest,run
from check_wavpack24_37 import blocks
from check_wavpack32_43 import extension_crc_offset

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
            for ch,layout,mask in [(7,'6.1',0x70f),(8,'7.1',0x63f)]:
                for bits in (16,24,32):
                    action='wavpack'+('' if bits==16 else str(bits));mn=-(1<<(bits-1));mx=(1<<(bits-1))-1
                    for pattern in ('random','zeros','ones','low','extreme','silence','dups'):
                        rng=random.Random(45+rate+ch+bits);vals=[rng.randint(mn,mx) for _ in range(n*ch)]
                        if pattern=='zeros':vals=[v&~255 for v in vals]
                        if pattern=='ones':vals=[v|255 for v in vals]
                        if pattern=='low':vals=[v>>12 for v in vals]
                        if pattern=='extreme':vals=([mn,mx,0,1,-1]*((n*ch+4)//5))[:n*ch]
                        if pattern=='silence':vals=[0]*len(vals)
                        if pattern=='dups':vals=[(v&~255)|(255 if v&256 else 0)for v in vals]
                        raw=b''.join(v.to_bytes(bits//8,'little',signed=True) for v in vals)
                        run([ff,'-v','error','-y','-f',f's{bits}le','-ar',rate,'-channel_layout',layout,'-i','pipe:','-c:a','wavpack','-bits_per_raw_sample',bits,ref],raw)
                        rows=blocks(ref.read_bytes());assert len(rows)>1 and all(k==n for k,_ in rows),(rate,ch,bits,pattern)
                        wire=b''.join(q for _,q in rows);assert run([fm,action+'-decode',rate,ch,-17],wire)==raw,(rate,ch,bits,pattern,'D')
                        coded=run([fm,action+'-encode',rate,ch,-17],raw);native.write_bytes(coded);assert coded[32:38]==bytes([0x4d,2,ch,mask&255,mask>>8,0])
                        assert run([fm,action+'-decode',rate,ch,-17],coded)==raw,(rate,ch,bits,pattern,'roundtrip')
                        stream=json.loads(run([fp,'-v','error','-show_streams','-of','json',native]))['streams'][0]
                        assert stream['channel_layout']==layout and int(stream['sample_rate'])==rate and int(stream['bits_per_raw_sample'])==bits
                        assert run([ff,'-v','error','-i',native,'-f',f's{bits}le','pipe:'])==raw,(rate,ch,bits,pattern,'E')
                        cases.append(dict(rate=rate,layout=layout,bits=bits,pattern=pattern,frames=n,sha=digest(raw)))
                        start=len(rows[0][1]);last=sum(len(q) for _,q in rows[:-1]);bad=[('index_overflow',wire[:16]+bytes([255])*4+wire[20:]),('bad_total',wire[:12]+bytes([1,0,0,0])+wire[16:]),('truncated',wire[:-1]),('extra_block',wire+wire),('main_crc',wire[:28]+bytes([wire[28]^1])+wire[29:]),('member_index_mismatch',wire[:start+16]+struct.pack('<I',1)+wire[start+20:]),('last_member_crc',wire[:last+28]+bytes([wire[last+28]^1])+wire[last+29:]),('noncanonical_high_mask',coded[:36]+bytes([coded[36]^1])+coded[37:])]
                        offset=0
                        for member_no,(_,member) in enumerate(blocks(coded)):
                            ext=extension_crc_offset(member)
                            if ext is not None:
                                at=offset+ext;bad.append((f'extension_crc_member_{member_no}',coded[:at]+bytes([coded[at]^1])+coded[at+1:]))
                            offset+=len(member)
                        for label,b in bad:
                            proc=subprocess.run([fm,action+'-decode',str(rate),str(ch),'0'],input=b,capture_output=True,timeout=60);assert proc.returncode and not proc.stdout,(rate,ch,bits,pattern,label);rejected.append([rate,ch,bits,pattern,label])
                    bad=[('unsupported_rate',action+'-decode',32000,ch,coded),('unsupported_channels',action+'-encode',rate,9,bytes(9*(bits//8))),('partial_pcm',action+'-encode',rate,ch,raw[:-1]),('wrong_depth','wavpack24-decode' if bits!=24 else 'wavpack32-decode',rate,ch,coded)]
                    for label,act,r,c,b in bad:
                        proc=subprocess.run([fm,act,str(r),str(c),'0'],input=b,capture_output=True,timeout=60);assert proc.returncode and not proc.stdout,(rate,ch,bits,label);rejected.append([rate,ch,bits,label])
    print(json.dumps(dict(profile='WavPack canonical 6.1 and 7.1 PCM16/24/32',cases=cases,rejected=rejected,candidate=o.candidate_sha,ffmpeg=o.ffmpeg_sha,ffprobe=o.ffprobe_sha),indent=2))
if __name__=='__main__':main()
