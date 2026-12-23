"""Bit-exact Duck DK4 comparisons for independent mono/stereo WAV blocks."""
import argparse, hashlib, json, pathlib, struct, subprocess

def digest(path):
    return hashlib.sha256(pathlib.Path(path).read_bytes()).hexdigest()

def run(argv,raw):
    p=subprocess.run(argv,input=raw,capture_output=True,timeout=30)
    if p.returncode:
        raise RuntimeError(p.stderr.decode(errors='replace'))
    return p.stdout

def riff_block(raw,ch,rate,frames):
    def chunk(tag,data):
        return tag+struct.pack('<I',len(data))+data+b'\0'*(len(data)%2)
    fmt=struct.pack('<HHIIHHHH',0x61,ch,rate,rate*len(raw)//frames,len(raw),4,2,frames)
    payload=b'WAVE'+chunk(b'fmt ',fmt)+chunk(b'fact',struct.pack('<I',frames))+chunk(b'data',raw)
    return b'RIFF'+struct.pack('<I',len(payload))+payload

def main():
    parser=argparse.ArgumentParser()
    for arg in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha'):
        parser.add_argument('--'+arg,required=True)
    a=parser.parse_args()
    if digest(a.candidate)!=a.candidate_sha or digest(a.ffmpeg)!=a.ffmpeg_sha:
        raise RuntimeError('binary hash mismatch')
    if a.ffmpeg_sha!='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651':
        raise RuntimeError('unqualified FFmpeg reference digest')
    version=run([a.ffmpeg,'-version'],b'').decode().splitlines()[0]
    if not version.startswith('ffmpeg version 9.1 '):
        raise RuntimeError('requires FFmpeg 9.1')
    cases=[]
    for ch in [1,2]:
        for rate in [8000,44100]:
            for length in [2,64,200]:
                frames=1+2*length
                raw=b''.join(struct.pack('<hBB',[-32000,32000][lane],(length+lane*23)%89,0) for lane in range(ch))
                raw+=bytes((i*73+length*17)%256 for i in range(length*ch))
                wav=riff_block(raw,ch,rate,frames)
                oracle=run([a.ffmpeg,'-v','error','-f','wav','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],wav)
                candidate=run([a.candidate,'decode','adpcm_ima_dk4',str(rate),str(ch)],raw)
                if len(candidate)!=frames*ch*2 or candidate!=oracle:
                    raise RuntimeError(f'DK4 mismatch {ch=} {rate=} {length=}')
                cases.append({'channels':ch,'rate':rate,'frames':frames,'pcm_sha256':hashlib.sha256(candidate).hexdigest()})
    print(json.dumps({'status':'PASS_BOUNDED','passed':len(cases),'candidate_sha256':a.candidate_sha,'reference_sha256':a.ffmpeg_sha,'reference_version':version,'cases':cases},indent=2))
if __name__=='__main__':main()
