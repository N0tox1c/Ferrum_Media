#!/usr/bin/env python3
"""Synthetic APE 3990 full named compression profiles, FFmpeg9.1 independent decode/demux."""
import argparse,struct,random,json,subprocess,tempfile
from pathlib import Path
from check_pcm_wire13 import digest,run
from check_wave06 import hexdump

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for key in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+key,type=Path,required=True);p.add_argument('--'+key+'-sha',required=True)
    o=p.parse_args();fm,ff,fp=(getattr(o,k).resolve() for k in ('candidate','ffmpeg','ffprobe'))
    for k,b in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]:
        assert digest(b.read_bytes())==getattr(o,k+'_sha')
        if k!='candidate':assert run([b,'-version']).startswith((k+' version 9.1 ').encode())
    cases=[];rejected=[]
    with tempfile.TemporaryDirectory() as td:
        f=Path(td)/'frame.ape';n=993
        for rate in (44100,48000):
            for ch in (1,2):
                for bits in (8,16,24):
                    for level in (1000,2000,3000,4000,5000):
                        lo=-(1<<(bits-1));hi=(1<<(bits-1))-1;fmt='u8' if bits==8 else f's{bits}le'
                        for pat in ('random','silence','ramp','pseudo','extreme'):
                            rng=random.Random(49+rate+ch+bits+level);vals=[rng.randint(lo,hi) for _ in range(n*ch)]
                            if pat=='silence':vals=[0]*len(vals)
                            if pat=='ramp':vals=[((i//ch)*(239+c*31)+c*7)%(1<<bits)+lo for i,c in ((i,i%ch) for i in range(len(vals)))]
                            if pat=='pseudo':vals=[((i//ch)*71)%(1<<bits)+lo for i in range(len(vals))]
                            if pat=='extreme':vals=([lo,hi,0,-1,1]*((n*ch+4)//5))[:n*ch]
                            raw=bytes((v+128)&255 for v in vals) if bits==8 else b''.join(v.to_bytes(bits//8,'little',signed=True) for v in vals)
                            carrier=run([fm,'ape-fixture49-file',rate,ch,bits,level],raw);f.write_bytes(carrier)
                            info=json.loads(run([fp,'-v','error','-show_streams','-show_packets','-show_data','-of','json',f]));stream=info['streams'][0];assert stream['codec_name']=='ape' and int(stream['sample_rate'])==rate and int(stream['channels'])==ch
                            extra=hexdump(stream['extradata']);assert extra==struct.pack('<HHH',3990,level,0),(rate,ch,bits,level,extra.hex())
                            assert len(info['packets'])==1
                            packet=hexdump(info['packets'][0]['data']);assert packet[:8]==struct.pack('<II',n,0) and len(packet)%4==0
                            truth=run([ff,'-v','error','-i',f,'-f',fmt,'pipe:']);actual=run([fm,'ape-profile49-decode',rate,ch,bits,level,-17],packet)
                            assert actual==truth==raw,(rate,ch,bits,level,pat)
                            cases.append(dict(rate=rate,channels=ch,bits=bits,level=level,pattern=pat,frames=n,sha=digest(actual)))
                            if pat=='random':
                                for reason,b in [('offset',packet[:4]+b'\1'+packet[5:]),('extent',packet[:3]),('unaligned',packet[:-1]),('crc',packet[:8]+bytes([packet[8]^32])+packet[9:]),('blocks',b'\xff'*4+packet[4:])]:
                                    proc=subprocess.run([fm,'ape-profile49-decode',str(rate),str(ch),str(bits),str(level),'0'],input=b,capture_output=True,timeout=60);assert proc.returncode and not proc.stdout,(rate,ch,bits,level,reason);rejected.append([rate,ch,bits,level,reason])
                                for reason,r,c,bb,ll in [('unsupported_level',rate,ch,bits,999),('unsupported_depth',rate,ch,32,level),('unsupported_rate',32000,ch,bits,level),('unsupported_channels',rate,3,bits,level)]:
                                    proc=subprocess.run([fm,'ape-profile49-decode',str(r),str(c),str(bb),str(ll),'0'],input=packet,capture_output=True,timeout=60);assert proc.returncode and not proc.stdout,(rate,ch,bits,level,reason);rejected.append([rate,ch,bits,level,reason])
    print(json.dumps(dict(profile='APE 3990 Fast/Normal/High/ExtraHigh/Insane U8/S16LE/S24LE mono/stereo aligned packets',cases=cases,rejected=rejected,candidate=o.candidate_sha,ffmpeg=o.ffmpeg_sha,ffprobe=o.ffprobe_sha),indent=2))
if __name__=='__main__':main()
