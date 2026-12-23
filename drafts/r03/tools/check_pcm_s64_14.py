#!/usr/bin/env python3
"""Signed 64-bit raw PCM LE/BE; exact signed integer bits in both directions."""
import argparse,json,struct,tempfile
from pathlib import Path
from check_pcm_wire13 import digest,run

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+name,required=True,type=Path)
        p.add_argument('--'+name+'-sha',required=True)
    a=p.parse_args()
    fm,ff,fp=a.candidate.resolve(),a.ffmpeg.resolve(),a.ffprobe.resolve()
    for path,pin in [(fm,a.candidate_sha),(ff,a.ffmpeg_sha),(fp,a.ffprobe_sha)]:
        if digest(path.read_bytes())!=pin: raise ValueError(f'{path} hash mismatch')
    if not run([ff,'-version']).startswith(b'ffmpeg version 9.1 '): raise ValueError('wrong oracle')
    mask=(1<<64)-1
    vals=[0,1,mask-1,mask,(1<<63)-1,1<<63,(1<<63)+1,(1<<53)+1]
    vals += [(0x1234567824321*i*i+0x10000001*i)&mask for i in range(248)]
    data=b''.join(x.to_bytes(8,'little') for x in vals)
    cases=[]
    for fmt in ('s64le','s64be'):
        expected=b''.join(x.to_bytes(8,'big' if fmt.endswith('be') else 'little') for x in vals)
        for ch in [1,2]:
            with tempfile.TemporaryDirectory() as tmp:
                wav=Path(tmp)/'source.wav'; nut=Path(tmp)/'reference.nut'; back=Path(tmp)/'back.wav'
                # 64-bit integer WAV is a carrier, not a Ferrum container claim.
                head=struct.pack('<HHIIHH',1,ch,48000,48000*ch*8,ch*8,64)
                wav.write_bytes(b'RIFF'+struct.pack('<I',36+len(data))+b'WAVEfmt '+struct.pack('<I',16)+head+b'data'+struct.pack('<I',len(data))+data)
                run([ff,'-v','error','-i',wav,'-c:a','pcm_'+fmt,'-f','nut',nut])
                info=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_entries','packet=pos,size:stream=codec_name','-of','json',nut]))
                packet,=info['packets']; stream,=info['streams']
                if stream['codec_name']!='pcm_'+fmt: raise ValueError('carrier codec mismatch')
                pos,n=int(packet['pos']),int(packet['size']); enclosing=nut.read_bytes()
                if n!=len(data) or not 0<=pos<=len(enclosing)-n: raise ValueError('carrier extent')
                ref=enclosing[pos:pos+n]
                coded=run([fm,'encode','pcm_'+fmt,48000,ch],data)
                decoded=run([fm,'decode','pcm_'+fmt,48000,ch],ref)
                if not (expected==ref==coded and decoded==data): raise ValueError('S64 bit mismatch')
                nut.write_bytes(enclosing[:pos]+coded+enclosing[pos+n:])
                run([ff,'-v','error','-i',nut,'-c:a','pcm_s64le','-f','wav',back])
                b=back.read_bytes(); offset=12; payload=None
                while offset+8<=len(b):
                    tag=b[offset:offset+4]; size=int.from_bytes(b[offset+4:offset+8],'little')
                    if offset+8+size>len(b): raise ValueError('WAV chunk extent')
                    if tag==b'data': payload=b[offset+8:offset+8+size]; break
                    offset+=8+size+(size&1)
                if payload!=data: raise ValueError('S64 cross-read bit mismatch')
            cases.append(dict(codec='pcm_'+fmt,channels=ch,lanes=len(vals),raw_sha=digest(data),wire_sha=digest(expected)))
    print(json.dumps(dict(profile='pcm_s64le/be, signed 64-bit LE storage, 48kHz mono/stereo',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases),indent=2))
if __name__=='__main__': main()
