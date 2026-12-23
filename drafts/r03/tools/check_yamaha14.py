"""Decode independent Yamaha WAV vectors; validate native lossy encoder by reference cross-read and RMSE."""
from check_dk4_14 import run,digest
import argparse,struct,json,math,hashlib
def wav(raw,ch,rate,frames):
    def chunk(tag,data):return tag+struct.pack('<I',len(data))+data+b'\0'*(len(data)%2)
    fmt=struct.pack('<HHIIHHHH',0x20,ch,rate,rate*len(raw)//frames,len(raw),4,2,frames)
    payload=b'WAVE'+chunk(b'fmt ',fmt)+chunk(b'fact',struct.pack('<I',frames))+chunk(b'data',raw)
    return b'RIFF'+struct.pack('<I',len(payload))+payload

def main():
    p=argparse.ArgumentParser()
    for arg in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha'):p.add_argument('--'+arg,required=True)
    a=p.parse_args()
    if digest(a.candidate)!=a.candidate_sha or digest(a.ffmpeg)!=a.ffmpeg_sha or a.ffmpeg_sha!='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651':raise RuntimeError('unqualified hash')
    version=run([a.ffmpeg,'-version'],b'').decode().splitlines()[0]
    if not version.startswith('ffmpeg version 9.1 '):raise RuntimeError(version)
    cases=[]
    for ch in [1,2]:
        for rate in [8000,44100]:
            for n in [64,512]:
                dec=lambda packet:run([a.ffmpeg,'-v','error','-f','wav','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],wav(packet,ch,rate,n))
                cand=lambda op,b:run([a.candidate,op,'adpcm_yamaha',str(rate),str(ch)],b)
                packet=bytes((i*73+17)%256 for i in range(n*ch//2))
                native=cand('decode',packet)
                if native!=dec(packet) or len(native)!=n*ch*2:raise RuntimeError('decode mismatch')
                cases.append({'mode':'decode','ch':ch,'rate':rate,'frames':n,'sha256':hashlib.sha256(native).hexdigest()})
                samples=[round(12000*math.sin(2*math.pi*(220+lane*110)*i/rate)) for i in range(n) for lane in range(ch)]
                pcm=struct.pack('<'+'h'*len(samples),*samples)
                coded=cand('encode',pcm);out=dec(coded)
                if out!=cand('decode',coded) or len(out)!=len(pcm) or len(coded)!=n*ch//2:raise RuntimeError('cross-read')
                ref=run([a.ffmpeg,'-v','error','-f','s16le','-ar',str(rate),'-ac',str(ch),'-i','pipe:0','-c:a','adpcm_yamaha','-block_size',str(n*ch//2),'-f','wav','pipe:1'],pcm)
                # stdout RIFF has streaming length; reference decoder outputs full padded block.
                ref_out=run([a.ffmpeg,'-v','error','-f','wav','-i','pipe:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],ref)[:len(pcm)]
                def rmse(x):
                    values=struct.unpack('<'+'h'*len(samples),x)
                    return math.sqrt(sum((i-j)**2 for i,j in zip(samples,values))/len(samples))
                e,baseline=rmse(out),rmse(ref_out)
                if e>baseline*1.10+1:raise RuntimeError(f'encoder RMSE {e}>{baseline}')
                cases.append({'mode':'encode-cross-read','ch':ch,'rate':rate,'frames':n,'native_rmse':e,'reference_rmse':baseline})
    print(json.dumps({'status':'PASS_BOUNDED','passed':len(cases),'candidate_sha256':a.candidate_sha,'reference_sha256':a.ffmpeg_sha,'reference_version':version,'cases':cases},indent=2))
if __name__=='__main__':main()
