#!/usr/bin/env python3
"""Raw CELT single-frame packet persistence vs pinned native FFmpeg Opus."""
import argparse,hashlib,json,math,random,struct,subprocess,tempfile,sys
from pathlib import Path
def sha(x):return hashlib.sha256(x).hexdigest()
def need(x,m):
    if not x:raise ValueError(m)
def run(args,data=None):
    p=subprocess.run(list(map(str,args)),input=data,capture_output=True,timeout=60)
    need(p.returncode==0,f'rc={p.returncode}: {p.stderr[:500]!r}')
    return p.stdout
def packets(b):
    pos=0;out=[];cur=bytearray()
    while pos<len(b):
        need(b[pos:pos+4]==b'OggS' and pos+27<=len(b),'invalid generated Ogg')
        n=b[pos+26];lacing=b[pos+27:pos+27+n];pos+=27+n
        for n in lacing:
            need(pos+n<=len(b),'invalid lacing');cur.extend(b[pos:pos+n]);pos+=n
            if n<255:out.append(bytes(cur));cur.clear()
    need(not cur,'unfinished Ogg packet');return out
def crc(data):
    r=0
    for b in data:
        r^=b<<24
        for _ in range(8):r=((r<<1)^ (0x04c11db7 if r&0x80000000 else 0))&0xffffffff
    return r
def page(data,seq,gran,flags):
    lacing=bytes([255]*(len(data)//255)+[len(data)%255])
    out=bytearray(b'OggS'+bytes([0,flags])+struct.pack('<QIII',gran,0x12345678,seq,0)+bytes([len(lacing)])+lacing+data)
    struct.pack_into('<I',out,22,crc(out));return out
def pcm(ch,count,noise=False):
    rng=random.Random(9217+ch)
    if noise:return struct.pack("<"+"h"*(ch*count),*(rng.randrange(-18000,18001) if i//(ch*1200)%3!=1 else 0 for i in range(count*ch)))
    return struct.pack('<'+'h'*(ch*count),*(round(9000*math.sin(2*math.pi*(337+211*(i%ch))*(i//ch)/48000)+
        4000*math.sin(2*math.pi*(991+173*(i%ch))*(i//ch)/48000)) for i in range(count*ch)))
def main():
    pa=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        pa.add_argument('--'+n,type=Path,required=True);pa.add_argument('--'+n+'-sha',required=True)
    pa.add_argument('--fixture-generator',type=Path,required=True)
    a=pa.parse_args()
    bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
    pins={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,v in pins.items():need(v==getattr(a,n+'_sha'),'binary pin mismatch')
    for n in ('ffmpeg','ffprobe'):need(run([bins[n],'-version']).decode().splitlines()[0].startswith(n+' version 9.1 '),'bad oracle version')
    fm,ff,fp=(bins[n] for n in ('candidate','ffmpeg','ffprobe'));gen=a.fixture_generator.resolve(strict=True)
    cases=[]
    with tempfile.TemporaryDirectory(prefix='r03-opus09-') as td:
        for ch,n,ms,noise in [(ch,n,ms,noise) for ch in (1,2) for noise in (False,True) for n,ms in ((120,'2.5'),(240,'5'),(480,'10'),(960,'20')) if ch==1 or n<=240]:
            data=run([gen,'-v','error','-f','s16le','-ar',48000,'-ac',ch,'-i','pipe:','-c:a','libopus','-application','lowdelay',
              '-frame_duration',ms,'-b:a',128000*ch,'-vbr','off','-f','ogg','pipe:'],pcm(ch,9600,noise))
            qs=packets(data);need(qs[0][:8]==b'OpusHead' and qs[1][:8]==b'OpusTags','missing Ogg headers')
            head=bytearray(qs[0]);head[10:12]=b'\0\0';need(head[9]==ch and head[18]==0,'unexpected stream mapping')
            audio=qs[2:];need(len(audio)>=5,'short stream')
            # Final granule is coded duration, not original trimmed length.
            carrier=page(head,0,0,2)+page(qs[1],1,0,0)
            seq=bytearray(struct.pack('>I',0))
            for i,b in enumerate(audio):
                need(len(b)>1 and b[0]&3==0 and b[0]>>3>=28 and (120<<(b[0]>>3&3))==n and ((b[0]>>2)&1)+1==ch,'fixture not supported fullband CELT code0')
                carrier+=page(b,i+2,(i+1)*n,4 if i==len(audio)-1 else 0)
                seq+=struct.pack('>qII',i*n,n,len(b))+b
            f=Path(td)/'coded.ogg';f.write_bytes(carrier)
            ref=run([ff,'-v','error','-c:a','opus','-i',f,'-c:a','pcm_f32le','-f','f32le','pipe:'])
            act=run([fm,'audio-sequence-decode','opus',48000,ch],seq)
            need(len(ref)==len(act)==len(audio)*n*ch*4,'coded sample extent differs')
            vals=list(zip(struct.iter_unpack('<f',ref),struct.iter_unpack('<f',act)))
            need(all(math.isfinite(x[0]) and math.isfinite(y[0]) for x,y in vals),'nonfinite PCM')
            err=sum((x[0]-y[0])**2 for x,y in vals);energy=sum(x[0]**2 for x,y in vals)
            snr=10*math.log10(energy/max(err,1e-30));peak=max(abs(x[0]-y[0]) for x,y in vals)
            # Opus decoder implementations can differ slightly; bounded signal error
            # is not RFC conformance-vector certification.
            row={'signal':'gated_noise' if noise else 'tone','channels':ch,'samples_per_packet':n,'packets':len(audio),'scalar_samples':len(vals),'snr_db':snr,'peak_abs':peak,'packet_sequence_sha256':sha(seq),'actual_sha256':sha(act),'reference_sha256':sha(ref)}
            # Check every lane independently: a loud left channel must not mask errors on the right.
            row['per_channel_snr_db']=[]
            for lane in range(ch):
                lane_values=vals[lane::ch]
                lane_error=sum((x[0]-y[0])**2 for x,y in lane_values)
                lane_energy=sum(x[0]**2 for x,y in lane_values)
                lane_snr=10*math.log10(lane_energy/max(lane_error,1e-30))
                need(lane_snr>=90,'channel quality below threshold')
                row['per_channel_snr_db'].append(lane_snr)
            cases.append(row); print(json.dumps(row),file=sys.stderr)
            need(snr>=90 and peak<=0.0001,'PCM comparison below scoped signal-quality threshold')
        # Mismatched channels, out-of-profile stereo durations, and malformed packets must fail.
        def stereo_packet(ms):
            ogg=run([gen,'-v','error','-f','s16le','-ar',48000,'-ac',2,'-i','pipe:','-c:a','libopus','-application','lowdelay',
              '-frame_duration',ms,'-b:a',256000,'-vbr','off','-f','ogg','pipe:'],pcm(2,1920))
            b=packets(ogg)[2]
            need(b[0]=={5:0xec,10:0xf4,20:0xfc}[ms],'unexpected stereo TOC')
            return b
        short,long10,long20=(stereo_packet(ms) for ms in (5,10,20))
        reject=[]
        for tag,ch,packet,count in [('stereo_as_mono',1,short,240),('stereo_20ms',2,long20,960),('stereo_10ms',2,long10,480),('wrong_duration',ch,audio[0],120 if n!=120 else 960),
            ('no_data_dtx',1,bytes([0xf8]),960)]:
            data=struct.pack('>IqII',0,0,count,len(packet))+packet
            result=subprocess.run([str(fm),'audio-sequence-decode','opus','48000',str(ch)],input=data,capture_output=True,timeout=60)
            need(result.returncode!=0 and not result.stdout,f'{tag} incorrectly emitted output')
            reject.append(tag)
    print(json.dumps({'passed':len(cases),'binaries':pins,'fixture_generator_sha256':sha(gen.read_bytes()),'cases':cases,'rejected':reject},indent=2))
if __name__=='__main__':
    try:main()
    except (ValueError,OSError,KeyError,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}));sys.exit(1)
