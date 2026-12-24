#!/usr/bin/env python3
"""DTS core BE16 framing vs pinned 9.1 dca encoder, demux packet offsets and independent decoded sample counts."""
import argparse,json,struct,tempfile,subprocess,random
from pathlib import Path
from check_pcm_wire13 import digest,run

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','ffprobe'):
        parser.add_argument('--'+name,required=True,type=Path);parser.add_argument('--'+name+'-sha',required=True)
    opt=parser.parse_args();fm,ff,fp=(getattr(opt,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
    for b,n in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
        if digest(b.read_bytes())!=getattr(opt,n+'_sha'):raise ValueError(n+' binary pin')
        if n!='candidate' and not run([b,'-version']).startswith((n+' version 9.1 ').encode()):raise ValueError(n+' version')
    cases=[];rejected=[]
    with tempfile.TemporaryDirectory() as td:
        carrier=Path(td)/'sample.dts'
        for rate in (8000,11025,12000,16000,22050,24000,32000,44100,48000):
            for layout,ch in (('mono',1),('stereo',2),('quad(side)',4),('5.0(side)',5),('5.1(side)',6)):
                rng=random.Random(1376+ch);raw=struct.pack('<'+'i'*(4096*ch),*(rng.randrange(-2**28,2**28) for _ in range(4096*ch)))
                coded=run([ff,'-v','error','-f','s32le','-ar',rate,'-ch_layout',layout,'-i','pipe:','-c:a','dca','-strict','-2','-b:a',768000,'-f','dts','pipe:'],raw)
                carrier.write_bytes(coded)
                meta=json.loads(run([fp,'-v','error','-f','dts','-show_packets','-show_streams','-of','json',carrier]))
                frames=json.loads(run([fp,'-v','error','-f','dts','-show_frames','-show_entries','frame=nb_samples','-of','json',carrier]))['frames']
                stream=meta['streams'][0];packets=meta['packets']
                if stream['codec_name']!='dts' or stream['profile']!='DTS' or stream['channels']!=ch or int(stream['sample_rate'])!=rate or len(frames)!=len(packets):raise ValueError('bad reference stream')
                expected=bytearray();pts=0;offset=0
                for packet,frame in zip(packets,frames):
                    size=int(packet['size']);pos=int(packet['pos']);n=int(frame['nb_samples'])
                    if pos!=offset or n!=512:raise ValueError('unexpected packet/decoded extent')
                    payload=coded[pos:pos+size]
                    expected.extend(struct.pack('>QIIHHq',pos,size,rate,ch,n,pts)+payload)
                    pts+=n;offset+=size
                if offset!=len(coded):raise ValueError('reference dropped bytes')
                for chunk in (1,7,17,4096):
                    actual=run([fm,'dts-parse',chunk],coded)
                    if actual!=expected:raise ValueError(f'DTS records mismatch {rate=} {layout=} {chunk=}')
                cases.append(dict(rate=rate,layout=layout,channels=ch,packets=len(packets),coded_samples=pts,bytes=offset,chunks=[1,7,17,4096],packet_records_sha256=digest(expected)))
        def mutate(data,index,mask):b=bytearray(data);b[index]^=mask;return bytes(b)
        for label,payload in [('bad_sync',mutate(coded,0,1)),('crc',mutate(coded,4,2)),('extension_flag',mutate(coded,10,0x10)),
           ('truncated',coded[:-1]),('truncated_header',coded[:11]),('trailing',coded+b'\0'),('garbage_prefix',b'\0'+coded),
           ('byte_swapped',b''.join(coded[i:i+2][::-1] for i in range(0,len(coded),2)))]:
            r=subprocess.run([fm,'dts-parse','17'],input=payload,capture_output=True,timeout=60)
            if not r.returncode or r.stdout:raise ValueError('expected rejection: '+label)
            rejected.append(label)
    print(json.dumps(dict(profile='DTS Core BE16 aligned parser; no DTS decode/HD/LE/14bit/CRC validation',candidate=opt.candidate_sha,ffmpeg=opt.ffmpeg_sha,ffprobe=opt.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
