#!/usr/bin/env python3
"""Opus CELT encode vs native FFmpeg9.1 decode and trusted libopus encode."""
import argparse,hashlib,json,math,random,struct,subprocess,sys,tempfile
from pathlib import Path
from check_opus09 import page,need,run
def sha(x):return hashlib.sha256(x).hexdigest()
def signal(ch,kind,n):
    rnd=random.Random(9217+ch);raw=[]
    for i in range(960*n):
        for j in range(ch):
            v=.3*math.sin(2*math.pi*(337+j*211)*i/48000)+.15*math.sin(2*math.pi*(997+j*173)*i/48000)
            if kind=='gated':v*=0 if (i//1100)%3==1 else 1
            elif kind=='noise':v=(rnd.random()-.5)*.8
            raw.append(v)
    return struct.pack('<'+'f'*len(raw),*raw)
def metric(expected,actual):
    need(len(expected)==len(actual)>0 and len(expected)%4==0,'PCM extent mismatch')
    values=[(a[0],b[0]) for a,b in zip(struct.iter_unpack('<f',expected),struct.iter_unpack('<f',actual))]
    need(all(math.isfinite(a) and math.isfinite(b) for a,b in values),'nonfinite PCM')
    err=sum((a-b)**2 for a,b in values);energy=sum(a*a for a,b in values)
    return {'scalars':len(values),'snr_db':10*math.log10(max(energy,1e-30)/max(err,1e-30)),'peak_abs':max(abs(a-b) for a,b in values)}
def parse(data,ch,origin,n):
    need(data[:4]==bytes(4),'invalid no-config marker')
    pos=4;rows=[]
    while pos<len(data):
        need(pos+24<=len(data),'truncated record')
        t,d,lead,trail,size=struct.unpack_from('>qIIII',data,pos);pos+=24
        i=len(rows)
        need(t==origin-120+i*960 and d==960,'packet clock')
        need(lead==(120 if i==0 else 0) and trail==(840 if i==n else 0),'packet trim metadata')
        need(size==480*ch and pos+size<=len(data),'CBR extent')
        q=data[pos:pos+size];pos+=size
        need(q[0]==(0xf8|((ch-1)<<2)),'not CELT fullband code 0')
        rows.append((t,d,lead,trail,q))
    need(len(rows)==n+1,'missing tail packet')
    need(sum(d-l-r for t,d,l,r,q in rows)==n*960,'audible extent')
    return rows
def ogg(rows,ch,trim):
    head=b'OpusHead'+bytes([1,ch])+struct.pack('<HIhB',120 if trim else 0,48000,0,0)
    tags=b'OpusTags'+struct.pack('<II',0,0);carrier=page(head,0,0,2)+page(tags,1,0,0)
    for i,(t,d,l,r,q) in enumerate(rows):
        last=i+1==len(rows)
        carrier+=page(q,i+2,(i+1)*960-(840 if trim and last else 0),4 if last else 0)
    return carrier
def main():
    pa=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        pa.add_argument('--'+n,type=Path,required=True);pa.add_argument('--'+n+'-sha',required=True)
    pa.add_argument('--fixture-generator',type=Path,required=True)
    a=pa.parse_args();bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
    pins={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,v in pins.items():need(v==getattr(a,n+'_sha'),'binary pin mismatch')
    for n in ('ffmpeg','ffprobe'):need(run([bins[n],'-version']).decode().splitlines()[0].startswith(n+' version 9.1 '),'bad oracle version')
    fm,ff,fp=(bins[n] for n in ('candidate','ffmpeg','ffprobe'));gen=a.fixture_generator.resolve(strict=True);cases=[]
    with tempfile.TemporaryDirectory(prefix='r03-opus-encode11-') as td:
        def decode(data,tag):
            f=Path(td)/f'{tag}.ogg';f.write_bytes(data)
            return run([ff,'-v','error','-c:a','opus','-i',f,'-c:a','pcm_f32le','-f','f32le','pipe:'])
        for ch in [1,2]:
            for kind in ['tone','gated','noise']:
                n=10;origin=-17 if ch==1 else 35;raw=signal(ch,kind,n)
                coded=run([fm,'opus-sequence-encode',48000,ch,origin],raw);rows=parse(coded,ch,origin,n)
                all_pcm=decode(ogg(rows,ch,False),'all');need(len(all_pcm)==(n+1)*960*ch*4,'coded extent')
                expected=all_pcm[120*ch*4:-840*ch*4];trimmed=decode(ogg(rows,ch,True),'trim')
                need(trimmed==expected,'explicit skip/trim mismatches oracle output')
                reference_ogg=run([gen,'-v','error','-f','f32le','-ar',48000,'-ac',ch,'-i','pipe:','-c:a','libopus',
                    '-application','lowdelay','-b:a',192000*ch,'-vbr','off','-frame_duration',20,'-f','ogg','pipe:'],raw)
                ref_pcm=decode(reference_ogg,'ref')
                ref=metric(raw,ref_pcm);q=metric(raw,trimmed)
                # Same bitrate/CBR/lowdelay trusted encoder comparison. White noise
                # is perceptually lossy; its waveform SNR is ~7.5 dB even for libopus.
                need(q['snr_db']>=ref['snr_db']-2.0 and q['peak_abs']<=ref['peak_abs']+0.07,'encoder quality regression against libopus')
                if kind!='noise':need(q['snr_db']>=30 and q['peak_abs']<=0.12,'tonal/transient quality regression')
                row={'ch':ch,'signal':kind,'packets':len(rows),'coded_bytes':sum(len(q) for _,_,_,_,q in rows),'quality':q,
                    'libopus_reference_quality':ref,'trimmed_sha256':sha(trimmed),'sequence_sha256':sha(coded)}
                if ch==1:
                    # Existing mono native decoder exact cross-read (coded, untrimmed).
                    seq=bytes(4)+b''.join(struct.pack('>qII',t,d,len(q))+q for t,d,l,r,q in rows)
                    native=run([fm,'audio-sequence-decode','opus',48000,1],seq)
                    compare=metric(all_pcm,native);need(compare['snr_db']>=90 and compare['peak_abs']<=0.0001,'mono crossread mismatch')
                    row['mono_native_crossread']=compare
                cases.append(row);print(json.dumps(row),file=sys.stderr)
    rejected=[]
    for label,rate,ch,data in [('partial',48000,1,bytes(4*959)),('nonfinite',48000,1,struct.pack('<f',float('nan'))+bytes(3836)),
      ('out_of_range',48000,1,struct.pack('<f',1.125)+bytes(3836)),('bad_rate',44100,1,bytes(3840))]:
        p=subprocess.run([str(fm),'opus-sequence-encode',str(rate),str(ch),'0'],input=data,capture_output=True,timeout=60)
        need(p.returncode!=0 and not p.stdout,f'{label} incorrectly emitted output');rejected.append(label)
    print(json.dumps({'passed':len(cases),'binaries':pins,'fixture_generator_sha256':sha(gen.read_bytes()),'cases':cases,'rejected':rejected},indent=2))
if __name__=='__main__':
    try:main()
    except (ValueError,OSError,KeyError,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}));sys.exit(1)
