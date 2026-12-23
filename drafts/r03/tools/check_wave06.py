#!/usr/bin/env python3
"""Wave06 independent reference comparisons; only bounded native profiles."""
import argparse,hashlib,io,json,math,random,re,struct,subprocess,sys,tempfile
from pathlib import Path
from fractions import Fraction
from PIL import Image, __version__ as PILLOW_VERSION
def sha(x):return hashlib.sha256(x).hexdigest()
def need(x,m):
    if not x:raise ValueError(m)
def run(args,data=None):
    p=subprocess.run([str(x) for x in args],input=data,capture_output=True,timeout=60)
    need(p.returncode==0,f'exit {p.returncode}: {p.stderr[:500]!r}')
    return p.stdout
def hexdump(text):
    return b''.join(bytes.fromhex(re.split(r'\s{2,}',l.split(':',1)[1].strip(),maxsplit=1)[0].replace(' ','')) for l in text.splitlines() if ':' in l)
def pcm(rate,ch,n,variant=0):
    rng=random.Random(449+variant)
    return struct.pack('<'+'h'*(n*ch),*(round(18000*math.sin(i/(ch*13)+0.4*(i%ch))) if variant==0 
        else rng.randrange(-32768,32768) if variant==1 else 0 for i in range(n*ch)))
def caf_ima(rate,ch,packet):
    return b'caff\0\1\0\0desc'+struct.pack('>Qd4sIIIII',32,float(rate),b'ima4',0,34*ch,64,ch,0)+b'data'+struct.pack('>QI',len(packet)+4,0)+packet
def caf_alac(cookie,packets,n):
    cfg=cookie[-24:];size=struct.unpack_from('>I',cfg)[0];ch=cfg[9];rate=struct.unpack_from('>I',cfg,20)[0]
    def chunk(k,data):return struct.pack('>4sQ',k,len(data))+data
    def var(n):
        a=[n&127];n>>=7
        while n:a.append(128+(n&127));n>>=7
        return bytes(reversed(a))
    desc=struct.pack('>d4sIIIII',rate,b'alac',0,0,size,ch,0)
    kuki=bytes.fromhex('0000000c66726d61616c616300000024616c616300000000')+cfg
    pakt=struct.pack('>qqii',len(packets),n,0,0)+b''.join(var(len(x)) for x in packets)
    return b'caff\0\1\0\0'+chunk(b'desc',desc)+chunk(b'kuki',kuki)+chunk(b'data',b'\0'*4+b''.join(packets))+chunk(b'pakt',pakt)
def metric(a,b):
    need(len(a)==len(b) and a,'unequal decoded dimensions')
    return {'max_abs':max(abs(x-y) for x,y in zip(a,b)),'rms':math.sqrt(sum((x-y)**2 for x,y in zip(a,b))/len(a))}
def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+n,type=Path,required=True);p.add_argument('--'+n+'-sha',required=True)
    a=p.parse_args()
    bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
    pins={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,v in pins.items():need(v==getattr(a,n+'_sha'),'different binary hash '+n)
    for n in ('ffmpeg','ffprobe'):need(run([bins[n],'-version']).decode().splitlines()[0].startswith(n+' version 9.1 '),'wrong reference')
    fm,ff,fp=(bins[n] for n in ('candidate','ffmpeg','ffprobe'))
    base=['-hide_banner','-loglevel','error','-nostdin']
    cases=[]
    def case(name,fn):
        try:cases.append({'name':name,'result':'PASS',**fn()})
        except (ValueError,OSError,subprocess.TimeoutExpired,KeyError,struct.error,UnicodeError) as e:
            cases.append({'name':name,'result':'FAIL','reason':str(e)})
    with tempfile.TemporaryDirectory(prefix='ferrum-wave06-') as tmp:
        root=Path(tmp)
        def probe(path,select='a:0'):
            return json.loads(run([fp,'-v','error','-show_streams','-show_packets','-show_data','-select_streams',select,'-of','json',path]))
        def ff_jpeg(data,pix):
            f=root/'image.jpg';f.write_bytes(data)
            oracle_pix=pix if pix=='gray' else pix.replace('yuv','yuvj')
            return run([ff,*base,'-i',f,'-frames:v',1,'-pix_fmt',oracle_pix,'-c:v','rawvideo','-threads',1,'-f','rawvideo','pipe:1'])
        for pix in ('gray','yuv444p','yuv422p','yuv420p'):
            def jpeg(pix=pix):
                checks=[]
                for w,h in ((1,1),(17,11),(64,40)):
                    raw=bytes((52+x*5+y*3)%256 for y in range(h) for x in range(w))
                    if pix!='gray':
                        cw=w if pix=='yuv444p' else (w+1)//2;ch=(h+1)//2 if pix=='yuv420p' else h
                        raw+=bytes(96+x%37 for x in range(cw*ch))+bytes(120+x%47 for x in range(cw*ch))
                    native=run([fm,'video-encode','mjpeg',pix,w,h],raw)
                    ours=run([fm,'video-decode','mjpeg',pix,w,h],native);ref=ff_jpeg(native,pix)
                    agreement=metric(ours,ref);distortion=metric(raw,ref)
                    need(agreement['max_abs']<=2,'native JPEG IDCT differs from reference')
                    need(distortion['rms']<=24,'native JPEG excessive distortion')
                    if pix=='gray':
                        img=Image.frombytes('L',(w,h),raw);buf=io.BytesIO();img.save(buf,format='JPEG',quality=84,optimize=True);external=buf.getvalue()
                    else:
                        external=run([ff,*base,'-f','rawvideo','-pix_fmt',pix.replace('yuv','yuvj'),'-s',f'{w}x{h}','-i','pipe:0','-frames:v',1,'-threads',1,'-flags:v','+bitexact','-c:v','mjpeg','-q:v',4,'-f','image2pipe','pipe:1'],raw)
                    back=run([fm,'video-decode','mjpeg',pix,w,h],external)
                    external_agreement=metric(back,ff_jpeg(external,pix))
                    need(external_agreement['max_abs']<=2,'reference JPEG decode tolerance')
                    checks.append({'dimensions':[w,h],'native_bytes':len(native),'reference_fixture_bytes':len(external),'native_idct_agreement':agreement,'native_encode_distortion':distortion,'external_idct_agreement':external_agreement})
                return {'checks':checks,'fixture_generator':'Pillow grayscale JPEG' if pix=='gray' else 'pinned FFmpeg9.1'}
            case('mjpeg:'+pix,jpeg)
        for ch in (1,2):
            def ima(ch=ch):
                rate=44100;raw=pcm(rate,ch,64)
                native=run([fm,'encode','adpcm_ima_qt',rate,ch],raw);need(len(native)==34*ch,'wrong IMA QT size')
                f=root/'native.caf';f.write_bytes(caf_ima(rate,ch,native))
                dec=run([ff,*base,'-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'])
                ours=run([fm,'decode','adpcm_ima_qt',rate,ch],native)
                need(ours==dec and len(ours)==len(raw),'IMA QT native reconstructed PCM mismatch')
                ref=root/'ref.caf';run([ff,*base,'-y','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:0','-c:a','adpcm_ima_qt','-f','caf',ref],raw)
                j=probe(ref);need(len(j['packets'])==1,'expected single IMA QT block')
                block=hexdump(j['packets'][0]['data']);need(len(block)==34*ch,'bad reference IMA block')
                actual=run([fm,'decode','adpcm_ima_qt',rate,ch],block)
                expected=run([ff,*base,'-i',ref,'-c:a','pcm_s16le','-f','s16le','pipe:1'])
                need(actual==expected and len(actual)==len(raw),'IMA QT reference block native decode mismatch')
                return {'channels':ch,'frames':64,'native_packet_sha256':sha(native),'reference_pcm_sha256':sha(expected)}
            case('ima_qt:'+str(ch),ima)
        for ch in (1,2):
            for variant in (0,1,2):
                def alac(ch=ch,variant=variant):
                    rate=44100;n=4096+159;raw=pcm(rate,ch,n,variant)
                    f=root/'ref.m4a';run([ff,*base,'-y','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:0','-c:a','alac',f],raw)
                    j=probe(f);s=j['streams'][0];cfg=hexdump(s['extradata']);need(len(cfg) in (24,36),'bad ALAC reference cookie')
                    packets=j['packets'];tb=Fraction(s['time_base']);offset=0;decoded=[];sizes=[];native=[]
                    for q in packets:
                        frames=Fraction(int(q['duration']))*tb*rate;need(frames.denominator==1,'fractional ALAC packet timing')
                        frames=int(frames);coded=hexdump(q['data']);payload=struct.pack('>I',len(cfg))+cfg+coded
                        out=run([fm,'alac-decode',rate,ch,frames,offset],payload)
                        need(len(out)==frames*ch*2,'ALAC decoded extent')
                        decoded.append(out)
                        data=raw[offset*ch*2:(offset+frames)*ch*2]
                        native.append(run([fm,'alac-encode',rate,ch,offset],struct.pack('>I',len(cfg))+cfg+data))
                        offset+=frames;sizes.append(len(coded))
                    need(offset==n and b''.join(decoded)==raw,'ALAC reference PCM mismatch')
                    nf=root/'native-alac.caf';nf.write_bytes(caf_alac(cfg,native,n))
                    native_pcm=run([ff,*base,'-i',nf,'-c:a','pcm_s16le','-f','s16le','pipe:1'])
                    need(native_pcm==raw,'ALAC native encode external decode mismatch')
                    if variant==2:need(sum(map(len,native))<len(raw)//4,'ALAC silence not actually compressed')
                    return {'channels':ch,'variant':variant,'frames':n,'reference_packet_sizes':sizes,'native_packet_sizes':list(map(len,native)),'pcm_sha256':sha(raw)}
                case(f'alac:{ch}:{variant}',alac)
        def tc(ms,comma):
            h,rem=divmod(ms,3600000);m,rem=divmod(rem,60000);s,ms=divmod(rem,1000)
            return f'{h:02}:{m:02}:{s:02}{comma}{ms:03}'
        for codec in ('subrip','webvtt'):
            def subtitle(codec=codec):
                cues=[(125,1625,'Привет, мир!\n第二行'),(2380,875,'A café — тест')]
                f=root/'source.srt';f.write_text(''.join(f'{i+1}\n{tc(pts,",")} --> {tc(pts+dur,",")}\n{text}\n\n' for i,(pts,dur,text) in enumerate(cues)),encoding='utf-8')
                suffix='.srt' if codec=='subrip' else '.vtt';target=root/('ref'+suffix)
                run([ff,*base,'-y','-i',f,'-c:s',codec,target])
                j=probe(target,'s:0');s=j['streams'][0];tb=Fraction(s['time_base']);records=[]
                need(len(j['packets'])==len(cues),'subtitle reference packet count')
                out_text=[]
                for i,(q,(pts,dur,text)) in enumerate(zip(j['packets'],cues)):
                    data=hexdump(q['data']);need(Fraction(int(q['pts']))*tb*1000==pts and Fraction(int(q['duration']))*tb*1000==dur,'subtitle reference timing')
                    decoded=run([fm,'subtitle-decode',codec,pts,dur],data)
                    need(decoded==text.encode(),'subtitle decoded Unicode mismatch')
                    encoded=run([fm,'subtitle-encode',codec,pts,dur],text.encode())
                    need(encoded==data,'subtitle elementary payload mismatch')
                    c=',' if codec=='subrip' else '.'
                    out_text.append((str(i+1)+'\n' if codec=='subrip' else '')+f'{tc(pts,c)} --> {tc(pts+dur,c)}\n'+encoded.decode()+'\n\n')
                    records.append({'pts_ms':pts,'duration_ms':dur,'payload_sha256':sha(data)})
                nf=root/('native'+suffix);nf.write_text(('WEBVTT\n\n' if codec=='webvtt' else '')+''.join(out_text),encoding='utf-8')
                other='subrip' if codec=='webvtt' else 'webvtt';of=root/('converted.srt' if other=='subrip' else 'converted.vtt')
                run([ff,*base,'-y','-i',nf,'-c:s',other,of])
                out=probe(of,'s:0');tb2=Fraction(out['streams'][0]['time_base']);need(len(out['packets'])==len(cues),'native wrapped subtitle count')
                for q,(pts,dur,text) in zip(out['packets'],cues):
                    need(hexdump(q['data'])==text.encode() and Fraction(int(q['pts']))*tb2*1000==pts and Fraction(int(q['duration']))*tb2*1000==dur,'native subtitle reference read')
                return {'cues':records}
            case('subtitle:'+codec,subtitle)
        def mov_text():
            cues=[(125,1625,'Привет, мир!\n第二行'),(2380,875,'A café — тест')]
            f=root/'source-mov.srt';f.write_text(''.join(f'{i+1}\n{tc(pts,",")} --> {tc(pts+dur,",")}\n{text}\n\n' for i,(pts,dur,text) in enumerate(cues)),encoding='utf-8')
            target=root/'ref-mov.mp4';run([ff,*base,'-y','-i',f,'-c:s','mov_text',target])
            j=probe(target,'s:0');tb=Fraction(j['streams'][0]['time_base']);records=[]
            nonempty=[q for q in j['packets'] if hexdump(q['data'])!=b'\0\0']
            need(len(nonempty)==len(cues),'mov_text nonempty reference packet count')
            for q,(pts,dur,text) in zip(nonempty,cues):
                data=hexdump(q['data'])
                need(Fraction(int(q['pts']))*tb*1000==pts and Fraction(int(q['duration']))*tb*1000==dur,'mov_text reference timing')
                need(run([fm,'subtitle-decode','mov_text',pts,dur],data)==text.encode(),'mov_text decoded Unicode mismatch')
                need(run([fm,'subtitle-encode','mov_text',pts,dur],text.encode())==data,'mov_text elementary payload mismatch')
                records.append({'pts_ms':pts,'duration_ms':dur,'payload_sha256':sha(data)})
            return {'cues':records}
        case('subtitle:mov_text',mov_text)
        def subtitle_extent():
            checks=[]
            for codec,raw in [('mov_text',b'x'*65535),('webvtt',b'&'*40000)]:
                coded=run([fm,'subtitle-encode',codec,0,1],raw)
                need(len(coded)>65536,'extent fixture not above former cap')
                back=run([fm,'subtitle-decode',codec,0,1],coded)
                need(back==raw,'cue extent roundtrip mismatch')
                checks.append({'codec':codec,'text_bytes':len(raw),'coded_bytes':len(coded),'sha256':sha(back)})
            return {'checks':checks}
        case('subtitle:fixture-extent',subtitle_extent)
    print(json.dumps({'scope':'Wave06 bounded native profiles only','binary_sha256':pins,'pillow_fixture_generator_version':PILLOW_VERSION,'cases':cases,'passed':sum(c['result']=='PASS' for c in cases),'total':len(cases)},indent=2))
    return 0 if all(c['result']=='PASS' for c in cases) else 1
if __name__=='__main__':sys.exit(main())
