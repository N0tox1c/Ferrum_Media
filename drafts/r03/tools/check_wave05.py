#!/usr/bin/env python3
"""Independent qualification for Wave05 bounded native profiles."""
import argparse, hashlib, json, math, random, re, struct, subprocess, sys, tempfile, zlib
from pathlib import Path
from fractions import Fraction
def sha(data): return hashlib.sha256(data).hexdigest()
def need(ok,msg):
    if not ok: raise ValueError(msg)
def run(args,data=None):
    p=subprocess.run([str(x) for x in args],input=data,capture_output=True,timeout=50)
    need(p.returncode==0,f'exit {p.returncode}: {p.stderr[:500]!r}')
    return p.stdout
def crc(data): return struct.pack('<I', zlib.crc32(data))
def tta_file(rate,ch,n,frames):
    header=struct.pack('<4sHHHII',b'TTA1',1,ch,16,rate,n)
    seek=b''.join(struct.pack('<I',len(f)) for f in frames)
    return header+crc(header)+seek+crc(seek)+b''.join(frames)
def tta_frames(data,rate,ch,n):
    need(data[:4]==b'TTA1' and struct.unpack_from('<HHHII',data,4)==(1,ch,16,rate,n),'TTA header mismatch')
    need(data[18:22]==crc(data[:18]),'TTA header crc')
    cnt=(n+(rate*256//245)-1)//(rate*256//245)
    seek=data[22:22+4*cnt];need(data[22+4*cnt:26+4*cnt]==crc(seek),'TTA seek table crc')
    p=26+4*cnt;result=[]
    for size, in struct.iter_unpack('<I',seek):
        f=data[p:p+size];need(len(f)==size and len(f)>4 and f[-4:]==crc(f[:-4]),'TTA frame CRC or extent')
        result.append(f);p+=size
    need(p==len(data),'TTA trailing bytes')
    return result
def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','ffprobe'):
        parser.add_argument('--'+name,type=Path,required=True);parser.add_argument('--'+name+'-sha',required=True)
    parser.add_argument('--fixture-generator',type=Path,required=True)
    a=parser.parse_args()
    bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
    pins={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,h in pins.items(): need(h==getattr(a,n+'_sha'),'unexpected binary hash '+n)
    for n in ('ffmpeg','ffprobe'):need(run([bins[n],'-version']).decode().splitlines()[0].startswith(n+' version 9.1 '),'wrong reference version')
    fm,ff,fp=(bins[n] for n in ('candidate','ffmpeg','ffprobe'))
    gen=a.fixture_generator.resolve(strict=True)
    base=['-hide_banner','-loglevel','error','-nostdin']
    cases=[]
    def case(name,fn):
        try: cases.append({'name':name,'result':'PASS',**fn()})
        except (ValueError,OSError,subprocess.TimeoutExpired,KeyError,struct.error,UnicodeError) as e:
            cases.append({'name':name,'result':'FAIL','reason':str(e)})
    with tempfile.TemporaryDirectory(prefix='ferrum-wave05-') as td:
        root=Path(td)
        for codec,suffix in [('sgi','.sgi'),('pcx','.pcx')]:
            for pix,ch in [('gray',1),('rgb24',3)]:
                def image(codec=codec,suffix=suffix,pix=pix,ch=ch):
                    checks=[]
                    for w,h in [(1,1),(5,3),(129,7)]:
                        raw=bytes((17 if i//(w*ch)%3==0 else (i*37+i//ch)%256) for i in range(w*h*ch))
                        native=run([fm,'video-encode',codec,pix,w,h],raw)
                        path=root/('native'+suffix);path.write_bytes(native)
                        oracle_pix='rgb24' if codec=='pcx' and pix=='gray' else pix
                        actual=run([ff,*base,'-i',path,'-frames:v',1,'-pix_fmt',oracle_pix,'-c:v','rawvideo','-threads',1,'-f','rawvideo','pipe:1'])
                        expected=b''.join(bytes([x])*3 for x in raw) if oracle_pix!=pix else raw
                        need(actual==expected,f'reference read mismatch {codec} {pix} {w}x{h}')
                        ref=run([ff,*base,'-f','rawvideo','-pix_fmt',pix,'-s',f'{w}x{h}','-i','pipe:0','-frames:v',1,'-threads',1,'-flags:v','+bitexact','-c:v',codec,'-f','image2pipe','pipe:1'],raw)
                        back=run([fm,'video-decode',codec,pix,w,h],ref)
                        need(back==raw,f'native read mismatch {codec} {pix} {w}x{h}')
                        checks.append({'size':[w,h],'pixels_sha256':sha(raw),'native_bytes':len(native),'reference_bytes':len(ref)})
                    return {'checks':checks}
                case(codec+':'+pix,image)
        for rate,ch,n in [(8000,1,1),(8000,2,127),(44100,1,46080),(48000,2,50155)]:
            def tta(rate=rate,ch=ch,n=n):
                n=min(n,rate*256//245)
                rng=random.Random(874+ch+n)
                raw=struct.pack('<'+'h'*(n*ch),*(rng.randrange(-32768,32768) if i%7==0 else round(27000*math.sin(i*0.017)) for i in range(n*ch)))
                encoded=run([fm,'tta-encode',rate,ch,0],raw)
                native=root/'native.tta';native.write_bytes(tta_file(rate,ch,n,[encoded]))
                refpcm=run([ff,*base,'-i',native,'-c:a','pcm_s16le','-f','s16le','pipe:1'])
                need(refpcm==raw,'TTA native -> reference PCM mismatch')
                ref=root/'ref.tta';run([ff,*base,'-y','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:0','-c:a','tta','-map_metadata','-1','-fflags','+bitexact',ref],raw)
                frames=tta_frames(ref.read_bytes(),rate,ch,n)
                need(len(frames)==1,'TTA expected single frame')
                actual=run([fm,'tta-decode',rate,ch,n,0],frames[0])
                need(actual==raw,'TTA reference -> native PCM mismatch')
                return {'rate':rate,'channels':ch,'frames':n,'samples_sha256':sha(raw),'native_bytes':len(encoded),'reference_bytes':len(frames[0])}
            case(f'tta:{rate}:{ch}:{n}',tta)
        for rate,ch,kbps in [(44100,2,128),(22050,1,64),(11025,1,32),(44100,2,0)]:
            def mp3(rate=rate,ch=ch,kbps=kbps):
                n=rate//2
                rng=random.Random(494);raw=struct.pack('<'+'h'*(n*ch),*((rng.randrange(-32768,32768) if i//(ch*2200)%3==1 else 0 if i//(ch*2200)%3==0 else round(19000*math.sin(i*.05))) for i in range(n*ch)))
                coding=['-b:a',str(kbps)+'k'] if kbps else ['-q:a','4']
                data=run([gen,*base,'-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:0','-c:a','libmp3lame',*coding,'-write_xing',0,'-id3v2_version',0,'-write_id3v1',0,'-f','mp3','pipe:1'],raw)
                f=root/'fixture.mp3';f.write_bytes(data)
                info=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-select_streams','a:0','-of','json',f]))
                s=info['streams'][0];tb=Fraction(s['time_base'])
                need(int(s['sample_rate'])==rate and int(s['channels'])==ch,'reference MP3 parameter mismatch')
                lines=run([fm,'mp3-parse'],data).decode().splitlines()
                expected=[];pts=0
                for p in info['packets']:
                    samples=Fraction(int(p['duration']))*tb*rate;need(samples.denominator==1,'fractional reference sample duration')
                    expected.append([int(p['size']),rate,ch,int(samples),pts,int(samples)]);pts+=int(samples)
                actual=[list(map(int,l.split())) for l in lines]
                need(actual==expected and sum(row[0] for row in actual)==len(data),'MP3 frame boundaries or timeline mismatch')
                need(kbps!=0 or len({row[0] for row in actual})>=3,'VBR fixture failed to exercise rate variation')
                return {'rate':rate,'channels':ch,'packets':len(actual),'sample_ticks':pts,'fixture_sha256':sha(data),'rate_mode':'CBR' if kbps else 'VBR'}
            case(f'mp3-parser:{rate}:{ch}:{kbps or "vbr"}',mp3)
        def extra_case():
            raw=bytes((i//7)%256 for i in range(32*32*3//2*5))
            mkv=root/'extra.mkv'; stripped=root/'stripped.mkv'
            run([ff,*base,'-f','rawvideo','-pix_fmt','yuv420p','-s','32x32','-framerate',25,'-i','pipe:0','-c:v','mpeg2video','-flags','+global_header','-g',2,'-bf',0,'-threads',1,mkv],raw)
            run([ff,*base,'-i',mkv,'-map','0:v:0','-c','copy','-bsf:v','extract_extradata=remove=1',stripped])
            def hexdump(text):
                return b''.join(bytes.fromhex(re.split(r'\s{2,}',l.split(':',1)[1].strip(),maxsplit=1)[0].replace(' ','')) for l in text.splitlines() if ':' in l)
            checks=[]
            for path in (mkv,stripped):
                j=json.loads(run([fp,'-v','error','-select_streams','v:0','-show_entries','stream=codec_name,extradata:packet=flags,size,data','-show_data','-of','json',path]))
                config=hexdump(j['streams'][0]['extradata'])
                packets=j['packets'];need(len(packets)==5 and config.startswith(b'\x00\x00\x01\xb3'),'wrong MPEG2 fixture')
                prefixed=sum(hexdump(p['data']).startswith(config) for p in packets)
                need(prefixed==(3 if path==mkv else 0),'MPEG2 fixture misses deduplication branch')
                for freq,native in [('all','all'),('keyframe','key')]:
                    actual=[run([fm,'mpeg2-dump-extra',native,'1' if 'K' in p['flags'] else '0'],struct.pack('>I',len(config))+config+hexdump(p['data'])) for p in packets]
                    hashes=run([ff,*base,'-i',path,'-map','0:v:0','-c','copy','-bsf:v','dump_extra=freq='+freq+',setts=pts=N:dts=N:duration=1','-f','framehash','-hash','sha256','pipe:1']).decode().splitlines()
                    expected=[(int(l.split(',')[-2].strip()),l.split(',')[-1].strip()) for l in hashes if l and not l.startswith('#')]
                    need([(len(p),sha(p)) for p in actual]==expected,'MPEG2 dump_extra packet sequence mismatch')
                    checks.append({'variant':path.name,'frequency':freq,'packets':len(packets),'already_prefixed':prefixed,'payload_sha256':sha(b''.join(actual))})
            return {'checks':checks}
        case('mpeg2-dump-extra',extra_case)
    report={'scope':'Wave05 bounded native profiles only','binary_sha256':pins,'mp3_fixture_generator':{'version':run([gen,'-version']).decode().splitlines()[0],'sha256':sha(gen.read_bytes())},'cases':cases,'passed':sum(c['result']=='PASS' for c in cases),'total':len(cases)}
    print(json.dumps(report,indent=2))
    return 0 if all(c['result']=='PASS' for c in cases) else 1
if __name__=='__main__':sys.exit(main())
