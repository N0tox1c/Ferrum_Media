"""FFmpeg 9.1 reference-only, narrow PCM16 WAV identity cross-read. No network."""
import argparse, hashlib, io, json, os, struct, subprocess, sys, wave
from pathlib import Path

def sha(path):
    h = hashlib.sha256()
    with path.open('rb') as f:
        for chunk in iter(lambda: f.read(1048576), b''): h.update(chunk)
    return h.hexdigest()
def require(test, message):
    if not test: raise ValueError(message)
def wav_bytes(rate,channels,pcm):
    b=io.BytesIO()
    with wave.open(b, 'wb') as w:
        w.setparams((channels,2,rate,0,'NONE','not compressed')); w.writeframes(pcm)
    return b.getvalue()
def eq_wav(path, rate, channels, pcm):
    with wave.open(str(path),'rb') as w:
        require((w.getframerate(),w.getnchannels(),w.getsampwidth(),w.getnframes())==
                (rate,channels,2,len(pcm)//(2*channels)), f'bad wave descriptor: {path}')
        require(w.readframes(w.getnframes()) == pcm, f'PCM mismatch: {path}')
def chunks(path):
    data=path.read_bytes()
    require(data[:4]==b'RIFF' and data[8:12]==b'WAVE' and
            int.from_bytes(data[4:8],'little')+8==len(data),'unexpected RIFF extents')
    result=[]; pos=12
    while pos < len(data):
        require(pos+8<=len(data),'short chunk')
        name, size=struct.unpack_from('<4sI',data,pos)
        payload=pos+8; end=payload+size; pos=end+(size&1)
        require(pos<=len(data),'bad chunk extents')
        result.append((name.decode('ascii'),data[payload:end]))
    return result

def main(a):
    base=Path(__file__).resolve().parent
    o=(base/a.run).resolve()
    require(o.parent==base,'run directory is one child')
    o.mkdir(exist_ok=False)
    report={'scope':'native little-endian RIFF/WAV PCM16 identity, no resample, no gate acceptance',
            'result':'RUNNING','binaries':{},'cases':{},'commands':[]}
    def call(args, *, want_fail=False):
        args=[str(x) for x in args]
        key='%02d' % (len(report['commands'])+1)
        p=subprocess.run(args,cwd=o,stdin=subprocess.DEVNULL, capture_output=True,timeout=30,env={**os.environ,'LC_ALL':'C'})
        (o/(key+'.stdout')).write_bytes(p.stdout); (o/(key+'.stderr')).write_bytes(p.stderr)
        report['commands'].append({'argv':args,'exit':p.returncode,'stdout':key+'.stdout','stderr':key+'.stderr'})
        require((p.returncode>0 if want_fail else p.returncode==0),f'unexpected command status {key}: {p.stderr[:1000]!r}')
        return p.stdout
    try:
        bins={}
        for name in ('ffmpeg','ffprobe','rffmpeg','rffprobe'):
            prog=Path(getattr(a,name)).resolve(strict=True); measured=sha(prog)
            require(measured==getattr(a,name+'_sha'),f'hash mismatch: {name}')
            bins[name]=str(prog); report['binaries'][name]={'path':str(prog),'sha256':measured}
        for name in ('ffmpeg','ffprobe'):
            v=call([bins[name],'-version']).decode().splitlines()[0]
            require(v.startswith(name+' version 9.1 ') or v==name+' version 9.1', f'unexpected upstream version: {v}')
            report['binaries'][name]['version']=v
        for chan, rate, n in [(1,44100,2049),(2,48000,3101)]:
            label=f'{chan}ch-{rate}'; c=report['cases'][label]={}
            # Asymmetric stereo and extremes catch endian, channel, sign and count errors.
            samples=[((i*521+j*11003+101)%65536)-32768 for i in range(n) for j in range(chan)]
            samples[:5]=[-32768,-1,0,1,32767]
            pcm=struct.pack('<%dh'%len(samples),*samples)
            def p(name): return o/(label+'-'+name)
            raw=p('source.raw'); raw.write_bytes(pcm)
            seed=p('source.wav'); seed.write_bytes(wav_bytes(rate,chan,pcm))
            native=p('rust.wav'); reference=p('reference.wav'); back=p('returned.wav')
            c.update({'channels':chan,'sample_rate':rate,'frames':n,'pcm_sha256':sha(raw)})
            call([bins['rffmpeg'],'-i',seed,native])
            eq_wav(native,rate,chan,pcm)
            probe=json.loads(call([bins['ffprobe'],'-v','error','-select_streams','a:0',
                '-show_entries','stream=codec_name,codec_type,sample_fmt,sample_rate,channels,bits_per_sample,time_base,duration_ts','-of','json',native]))
            require(len(probe['streams'])==1,'upstream probe did not see one audio stream')
            s=probe['streams'][0]
            require((s.get('codec_name'),s.get('codec_type'),s.get('sample_fmt'),
                int(s['sample_rate']),s.get('channels'),s.get('bits_per_sample'),s.get('time_base'),s.get('duration_ts'))==
                ('pcm_s16le','audio','s16',rate,chan,16,'1/'+str(rate),n),f'bad upstream probe: {s}')
            ref_dec=p('reference-decoded.raw')
            call([bins['ffmpeg'],'-nostdin','-v','error','-i',native,'-map','0:a:0','-c:a','pcm_s16le','-f','s16le',ref_dec])
            require(ref_dec.read_bytes()==pcm,'reference decoder samples differ')
            call([bins['ffmpeg'],'-nostdin','-v','error','-f','s16le','-ar',rate,'-ac',chan,'-i',raw,
                  '-map','0:a:0','-c:a','pcm_s16le','-metadata','title=Ferrum PCM identity fixture',
                  '-f','wav',reference])
            cc=chunks(reference); c['reference_chunks']=[(name,len(buf)) for name,buf in cc]
            require(any(name=='LIST' and buf.startswith(b'INFO') and b'Ferrum PCM identity fixture' in buf
                        for name,buf in cc),'reference muxer did not write requested metadata')
            rp=json.loads(call([bins['rffprobe'],reference]))
            require(all(rp.get(key)==value for key,value in dict(format='wav',codec='pcm_s16le',
                         sample_rate=rate,channels=chan,frames=n,header_only=True).items()),f'wrong R02 probe fields: {rp}')
            require(rp['skipped_chunks']==sum(name not in ('fmt ','data') for name,buf in cc),'skipped count mismatch')
            fail=p('must-not-exist.wav')
            call([bins['rffmpeg'],'-i',reference,fail],want_fail=True)
            require(not fail.exists(),'metadata refusal published a file')
            call([bins['rffmpeg'],'-i',reference,'--allow-metadata-loss',back])
            eq_wav(back,rate,chan,pcm)
            require([name for name,buf in chunks(back)]==['fmt ','data'],'unexpected output metadata')
            c.update({'rust_wav_sha256':sha(native),'reference_wav_sha256':sha(reference),
                      'roundtrip_wav_sha256':sha(back),'reference_decoded_raw_sha256':sha(ref_dec),
                      'reference_probe':s,'draft_probe':rp,'result':'PASS'})
        report['result']='PASS'
    except Exception as e:
        report.update(result='FAIL',error=str(e))
        raise
    finally:
        (o/'report.json').write_text(json.dumps(report,indent=2)+'\n')

if __name__=='__main__':
    ap=argparse.ArgumentParser(description=__doc__)
    ap.add_argument('--run',default='run01')
    for key in ('ffmpeg','ffprobe','rffmpeg','rffprobe'):
        ap.add_argument('--'+key,required=True)
        ap.add_argument('--'+key+'-sha',required=True)
    main(ap.parse_args())
