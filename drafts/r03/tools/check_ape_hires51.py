#!/usr/bin/env python3
"""High-rate APE3990 packet cross-read; the encoder creates technical fixtures only."""
import argparse, json, struct, subprocess, tempfile
from pathlib import Path
from check_pcm_wire13 import digest, run

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ('candidate', 'ffmpeg', 'ffprobe'):
        parser.add_argument('--'+name, type=Path, required=True)
        parser.add_argument('--'+name+'-sha', required=True)
    opt = parser.parse_args()
    fm, ff, fp = [getattr(opt, name).resolve() for name in ('candidate','ffmpeg','ffprobe')]
    for name, tool in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]:
        assert digest(tool.read_bytes()) == getattr(opt, name+'_sha')
        if name != 'candidate':
            assert run([tool,'-version']).startswith((name+' version 9.1 ').encode())
    cases, rejected = [], []
    def negative(cmd, data, label):
        r = subprocess.run(list(map(str,cmd)), input=data, capture_output=True, timeout=30)
        assert r.returncode and not r.stdout, label
        rejected.append(label)
    with tempfile.TemporaryDirectory() as td:
        file = Path(td)/'test.ape'
        # Entire cross-product at modest length + separate old/new extent boundaries.
        matrix = [(r,c,b,l,97) for r in (88200,96000,176400,192000) for c in (1,2)
                  for b in (8,16,24) for l in (1000,2000,3000,4000,5000)]
        matrix.extend([(44100,1,16,1000,32769),(96000,2,24,2000,73727),
                       (192000,2,24,2000,73728),(48000,1,8,3000,73728)])
        for rate,ch,bits,level,n in matrix:
            mask = (1<<bits)-1
            # Integer counters with different steps for each channel; never playable music.
            raw = b''.join(((i*17+(i%ch)*913+((i//97)^0x5555))&mask).to_bytes(bits//8,'little')
                           for i in range(n*ch))
            carrier = run([fm,'ape-fixture49-file',rate,ch,bits,level],raw)
            file.write_bytes(carrier)
            stream = json.loads(run([fp,'-v','error','-show_streams','-of','json',file]))['streams'][0]
            assert stream['codec_name']=='ape' and int(stream['sample_rate'])==rate and int(stream['channels'])==ch
            fmt = 'u8' if bits==8 else f's{bits}le'
            truth = run([ff,'-v','error','-i',file,'-f',fmt,'-'])
            packet = run([ff,'-v','error','-i',file,'-map','0:a:0','-c','copy','-f','data','-'])
            assert packet[:8]==struct.pack('<II',n,0)
            cmd=[fm,'ape-profile49-decode',rate,ch,bits,level,-93]
            assert run(cmd,packet)==truth==raw, (rate,ch,bits,level,n)
            cases.append(dict(rate=rate,channels=ch,bits=bits,level=level,blocks=n,pcm_sha=digest(raw)))
            if n>32768:
                negative(cmd,struct.pack('<I',73729)+packet[4:],['blocks',rate,n])
                negative(cmd,packet[:8]+bytes([packet[8]^32])+packet[9:],['crc',rate,n])
                negative(cmd[:-1]+[2**63-2],packet,['pts_overflow',rate,n])
            if n==97 and ch==1 and bits==16 and level==1000:
                negative([fm,'ape-profile49-decode',rate+1,ch,bits,level,0],packet,['clock',rate+1])
    print(json.dumps(dict(profile='APE3990 high-rate + aligned bounded frames through 73728 blocks',
        candidate=opt.candidate_sha,ffmpeg=opt.ffmpeg_sha,ffprobe=opt.ffprobe_sha,cases=cases,rejected=rejected)))
if __name__=='__main__':main()
