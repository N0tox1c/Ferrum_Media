#!/usr/bin/env python3
"""WavPack canonical surround F32LE IEEE-754 bit patterns, pinned FFmpeg9.1."""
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
            for ch,layout in [(3,'3.0'),(4,'quad'),(5,'5.0'),(6,'5.1'),(7,'6.1'),(8,'7.1')]:
                for pattern in ('ordinary','random','normalbits','signedzero','subnormal','special','finitewide','silence','low1','low2','low24'):
                    rng=random.Random(46+rate+ch);vals=[rng.getrandbits(32)for _ in range(n*ch)]
                    if pattern=='ordinary':vals=[struct.unpack('<I',struct.pack('<f',rng.uniform(-1,1)))[0]for _ in vals]
                    if pattern=='normalbits':vals=[(v&0x807fffff)|(rng.randrange(1,255)<<23)for v in vals]
                    if pattern=='signedzero':vals=[v&0x80000000 for v in vals]
                    if pattern=='subnormal':vals=[v&0x807fffff for v in vals]
                    if pattern=='special':vals=([0,0x80000000,0x7f800000,0xff800000,0x7fc00001,0xffc12345,0x7f800001,0x00000001,0x807fffff,0x7f7fffff]*n)[:len(vals)]
                    if pattern=='finitewide':vals=[v if v&0x7f800000!=0x7f800000 else v&0xfeffffff for v in vals]
                    if pattern=='silence':vals=[0]*len(vals)
                    if pattern.startswith('low'):
                        max_exp=int(pattern[3:]);vals=[(v&0x807fffff)|(rng.randrange(max_exp+1)<<23)for v in vals]
                    raw=struct.pack('<'+'I'*len(vals),*vals)
                    run([ff,'-v','error','-y','-f','f32le','-ar',rate,'-channel_layout',layout,'-i','pipe:','-c:a','wavpack',ref],raw)
                    rows=blocks(ref.read_bytes());assert len(rows)>1 and all(k==n for k,_ in rows),(rate,ch,pattern)
                    wire=b''.join(q for _,q in rows);truth=run([ff,'-v','error','-i',ref,'-f','f32le','pipe:']);assert truth==raw
                    d=subprocess.run([fm,'wavpackf32-decode',str(rate),str(ch),'-17'],input=wire,capture_output=True,timeout=60)
                    # Pinned foreign low-anchor/subnormal literal fixup may
                    # fail its CRC; reject rather than return corrupt output.
                    accepted=pattern not in ('low2','low24') and not (ch==5 and pattern=='special')
                    if accepted:assert d.returncode==0 and d.stdout==raw,(rate,ch,pattern,'D',d.stderr)
                    else:assert d.returncode and not d.stdout,(rate,ch,pattern,'strict low-anchor reject');rejected.append([rate,ch,pattern,'foreign_member_crc'])
                    coded=run([fm,'wavpackf32-encode',rate,ch,-17],raw);native.write_bytes(coded)
                    assert run([fm,'wavpackf32-decode',rate,ch,-17],coded)==raw,(rate,ch,pattern,'roundtrip')
                    stream=json.loads(run([fp,'-v','error','-show_streams','-of','json',native]))['streams'][0]
                    assert stream['channel_layout']==layout and int(stream['sample_rate'])==rate and stream['sample_fmt']=='fltp'
                    assert run([ff,'-v','error','-i',native,'-f','f32le','pipe:'])==raw,(rate,ch,pattern,'E')
                    cases.append(dict(rate=rate,layout=layout,pattern=pattern,frames=n,foreign_decode=accepted,sha=digest(raw)))
                    bad=[('index_overflow',coded[:16]+bytes([255])*4+coded[20:]),('bad_total',coded[:12]+bytes([1,0,0,0])+coded[16:]),('truncated',coded[:-1]),('extra_block',coded+coded),('main_crc',coded[:28]+bytes([coded[28]^1])+coded[29:]),('float_and_int32_flags',coded[:25]+bytes([coded[25]|1])+coded[26:])]
                    start=len(rows[0][1]);last=sum(len(q) for _,q in rows[:-1]);mask_byte=36 if ch>6 else 35
                    bad.extend([('member_index_mismatch',wire[:start+16]+struct.pack('<I',1)+wire[start+20:]),('last_member_crc',wire[:last+28]+bytes([wire[last+28]^1])+wire[last+29:]),('noncanonical_mask',coded[:mask_byte]+bytes([coded[mask_byte]^1])+coded[mask_byte+1:])])
                    offset=0
                    for member_no,(_,member) in enumerate(blocks(coded)):
                        ext=extension_crc_offset(member)
                        if ext is not None:
                            at=offset+ext;bad.append((f'extension_crc_member_{member_no}',coded[:at]+bytes([coded[at]^1])+coded[at+1:]))
                        offset+=len(member)
                    for label,b in bad:
                        proc=subprocess.run([fm,'wavpackf32-decode',str(rate),str(ch),'0'],input=b,capture_output=True,timeout=60);assert proc.returncode and not proc.stdout,(rate,ch,pattern,label);rejected.append([rate,ch,pattern,label])
                bad=[('unsupported_rate','wavpackf32-decode',32000,ch,coded),('unsupported_channels','wavpackf32-encode',rate,9,bytes(36)),('partial_pcm','wavpackf32-encode',rate,ch,raw[:-1]),('wrong_depth','wavpack32-decode',rate,ch,coded)]
                for label,act,r,c,b in bad:
                    proc=subprocess.run([fm,act,str(r),str(c),'0'],input=b,capture_output=True,timeout=60);assert proc.returncode and not proc.stdout,(rate,ch,label);rejected.append([rate,ch,label])
    print(json.dumps(dict(profile='WavPack native FLOAT_DATA canonical surround with per-member CRC and strict foreign low anchor gate',cases=cases,rejected=rejected,candidate=o.candidate_sha,ffmpeg=o.ffmpeg_sha,ffprobe=o.ffprobe_sha),indent=2))
if __name__=='__main__':main()
