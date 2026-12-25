#!/usr/bin/env python3
"""Check bounded native Rust/Symphonia decode via stateful packet fixture."""
import argparse,hashlib,json,math,random,re,struct,subprocess,sys,tempfile
from pathlib import Path
from fractions import Fraction
def sha(x):return hashlib.sha256(x).hexdigest()
def need(x,m):
    if not x:raise ValueError(m)
def run(args,data=None):
    p=subprocess.run([str(x) for x in args],input=data,capture_output=True,timeout=60)
    need(p.returncode==0,f'exit {p.returncode}: {p.stderr[:600]!r}')
    return p.stdout
def hexdump(text):
    return b''.join(bytes.fromhex(re.split(r'\s{2,}',l.split(':',1)[1].strip(),maxsplit=1)[0].replace(' ','')) for l in text.splitlines() if ':' in l)
def pcm(rate,ch,n):
    rng=random.Random(93+ch)
    return struct.pack('<'+'h'*(n*ch),*(round(15000*math.sin(i/(ch*13)+0.4*(i%ch))) if i//(ch*1000)%3!=1 else rng.randrange(-16000,16000) for i in range(n*ch)))
def pack(cfg,records):
    return struct.pack('>I',len(cfg))+cfg+b''.join(struct.pack('>qII',pts,dur,len(data))+data for pts,dur,data in records)
def metric(out,ref):
    need(len(out)==len(ref) and len(out)%4==0 and out,'float output extent mismatch')
    values=[(x[0],y[0]) for x,y in zip(struct.iter_unpack('<f',out),struct.iter_unpack('<f',ref))]
    need(all(math.isfinite(a) and math.isfinite(b) for a,b in values),'non-finite sample')
    diff=[a-b for a,b in values];rms=math.sqrt(sum(x*x for x in diff)/len(diff));peak=max(abs(x) for x in diff)
    return {'scalars':len(diff),'peak_abs':peak,'rms_abs':rms,'actual_sha256':sha(out),'ref_sha256':sha(ref)}
def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        parser.add_argument('--'+n,type=Path,required=True);parser.add_argument('--'+n+'-sha',required=True)
    parser.add_argument('--fixture-generator',type=Path,required=True)
    a=parser.parse_args()
    bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')};pins={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,v in pins.items():need(v==getattr(a,n+'_sha'),'unexpected binary SHA '+n)
    for n in ('ffmpeg','ffprobe'):need(run([bins[n],'-version']).decode().splitlines()[0].startswith(n+' version 9.1 '),'wrong reference version')
    fm,ff,fp=(bins[n] for n in ('candidate','ffmpeg','ffprobe'));gen=a.fixture_generator.resolve(strict=True)
    base=['-hide_banner','-loglevel','error','-nostdin'];cases=[]
    def case(name,fn):
        if not name.startswith("aac-lc:"):return
        try:cases.append({'name':name,'result':'PASS',**fn()})
        except (ValueError,OSError,subprocess.TimeoutExpired,KeyError,struct.error,UnicodeError) as e:
            cases.append({'name':name,'result':'FAIL','reason':str(e)})
    with tempfile.TemporaryDirectory(prefix='ferrum-wave07-') as td:
        root=Path(td)
        def probe(f,demux=None):
            return json.loads(run([fp,'-v','error',*(['-f',demux] if demux else []),'-select_streams','a:0','-show_packets','-show_streams','-show_data','-of','json',f]))
        def ff_pcm(f,demux=None,decoder=None):
            return run([ff,*base,*(['-f',demux] if demux else []),*(['-c:a',decoder] if decoder else []),'-i',f,'-c:a','pcm_f32le','-f','f32le','pipe:1'])
        for codec,rate,ch,nonzero in [('mp1',44100,2,False),('mp1',44100,2,True),('mp2',44100,2,True),('mp2',48000,1,True),('mp3',44100,2,True),('mp3',22050,1,True),('mp3',11025,1,True)]:
            def mpeg(codec=codec,rate=rate,ch=ch,nonzero=nonzero):
                f=root/('input.'+codec);demux='mp3'
                if codec=='mp1':
                    if nonzero:
                        sample=(Path(__file__).parent/'fixtures/wave07-mp1-nonzero.mpa').read_bytes()
                        need(sha(sample)=='bab6be7894a34c0565c3072cf6c1e96e8d6453ca8fad8991417b298943e88c8e','MP1 nonzero fixture SHA mismatch');f.write_bytes(sample)
                    else:f.write_bytes((bytes.fromhex('ffff4000')+bytes(132))*12)
                else:
                    raw=pcm(rate,ch,rate//3)
                    encoder='mp2' if codec=='mp2' else 'libmp3lame';fmt='mp2' if codec=='mp2' else 'mp3'
                    generator=ff if codec=='mp2' else gen
                    flags=[] if codec=='mp2' else ['-write_xing',0,'-id3v2_version',0,'-write_id3v1',0]
                    run([generator,*base,'-y','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:0','-c:a',encoder,'-b:a', '128k' if rate>=32000 else '48k',*flags,'-f',fmt,f],raw)
                j=probe(f,demux);s=j['streams'][0];need(s['codec_name']==codec and int(s['sample_rate'])==rate and int(s['channels'])==ch,'MPEG reference stream mismatch')
                tb=Fraction(s['time_base']);pts=0;records=[]
                for q in j['packets']:
                    n=Fraction(int(q['duration']))*tb*rate;need(n.denominator==1,'MPEG fractional duration');n=int(n)
                    records.append((pts,n,hexdump(q['data'])));pts+=n
                out=run([fm,'audio-sequence-decode',codec,rate,ch],pack(b'',records));ref=ff_pcm(f,demux,codec+'float')
                m=metric(out,ref);need(m['peak_abs']<=1e-4 and m['rms_abs']<=2e-5,'MPEG decoded sample tolerance exceeded')
                if codec=='mp1' and nonzero:need(any(abs(v[0])>0.01 for v in struct.iter_unpack('<f',ref)),'MP1 nonzero fixture is silent')
                return {'packets':len(records),'fixture_sha256':sha(f.read_bytes()),'comparison':m}
            case(f'{codec}:{rate}:{ch}'+(':nonzero' if codec=='mp1' and nonzero else ':silence' if codec=='mp1' else ''),mpeg)
        for rate,ch in [(44100,2),(48000,1),(32000,2)]:
            def aac(rate=rate,ch=ch):
                raw=pcm(rate,ch,rate//3);f=root/'input.aac'
                run([ff,*base,'-y','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:0','-c:a','aac','-profile:a','aac_low','-b:a','128k','-f','adts',f],raw)
                j=probe(f,'aac');s=j['streams'][0];need(int(s['sample_rate'])==rate and int(s['channels'])==ch,'AAC profile mismatch')
                records=[];cfg=None
                for i,q in enumerate(j['packets']):
                    b=hexdump(q['data']);need(len(b)>=8 and b[0]==255 and b[1]&1==1,'unexpected ADTS header')
                    asc=bytes([(2<<3)|((b[2]>>2)&0x0f)>>1, (((b[2]>>2)&1)<<7)|((b[2]&1)<<5)|((b[3]>>6)<<3)])
                    if cfg is None:cfg=asc
                    need(cfg==asc,'AAC config change')
                    records.append((i*1024,1024,b[7:]))
                out=run([fm,'audio-sequence-decode','aac',rate,ch],pack(cfg,records));ref=ff_pcm(f,'aac','aac')
                m=metric(out,ref);need(m['peak_abs']<=1e-4 and m['rms_abs']<=2e-5,'AAC decoded sample tolerance exceeded')
                return {'packets':len(records),'asc':cfg.hex(),'comparison':m}
            case(f'aac-lc:{rate}:{ch}',aac)
        for rate,ch in [(44100,2),(48000,1)]:
            def vorbis(rate=rate,ch=ch):
                raw=pcm(rate,ch,rate//2);f=root/'input.ogg'
                run([gen,*base,'-y','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:0','-c:a','libvorbis','-q:a',4,f],raw)
                j=probe(f);s=j['streams'][0];cfg=hexdump(s['extradata']);need(cfg[0]==2 and int(s['channels'])==ch,'Vorbis setup mismatch')
                qs=j['packets'];tb=Fraction(s['time_base']);records=[(0,0,hexdump(qs[0]['data']))];pts=0
                needed=0
                for q in qs[1:-1]:
                    need(not q.get('side_data_list'),'unexpected nonterminal trim')
                    n=Fraction(int(q['duration']))*tb*rate;need(n.denominator==1,'Vorbis fractional duration');n=int(n)
                    need(n>0,'nonpositive nonterminal duration')
                    records.append((pts,n,hexdump(q['data'])));pts+=n
                out=run([fm,'audio-sequence-decode','vorbis',rate,ch],pack(cfg,records))
                ref=ff_pcm(f);need(len(ref)>=pts*ch*4,'reference output shorter than selected nonterminal prefix')
                m=metric(out,ref[:pts*ch*4]);need(m['peak_abs']<=1e-4 and m['rms_abs']<=2e-5,'Vorbis decoded sample tolerance exceeded')
                return {'packets':len(records),'excluded_terminal_packet':True,'primer_no_pcm':True,'comparison':m}
            case(f'vorbis:{rate}:{ch}',vorbis)
        for rate,ch,bitrate in [(44100,2,192),(48000,1,128),(32000,2,192)]:
            def ac3(rate=rate,ch=ch,bitrate=bitrate):
                f=root/'input.ac3';raw=pcm(rate,ch,rate//3)
                run([ff,*base,'-y','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:0','-c:a','ac3','-b:a',f'{bitrate}k','-f','ac3',f],raw)
                j=probe(f,'ac3');s=j['streams'][0];tb=Fraction(s['time_base']);pts=0;expected=[]
                for q in j['packets']:
                    n=Fraction(int(q['duration']))*tb*rate;need(abs(n-1536)<=tb*rate,'AC3 reference duration exceeds one demux tick tolerance')
                    expected.append([int(q['size']),rate,ch,1536,pts,1536]);pts+=1536
                actual=[list(map(int,l.split())) for l in run([fm,'ac3-parse'],f.read_bytes()).decode().splitlines()]
                need(actual==expected and sum(x[0] for x in actual)==f.stat().st_size,'AC3 frame boundary or sample clock mismatch')
                return {'packets':len(actual),'sample_ticks':pts,'fixture_sha256':sha(f.read_bytes())}
            case(f'ac3-parser:{rate}:{ch}',ac3)
    print(json.dumps({'scope':'Wave07 bounded decode / parser only','binary_sha256':pins,'fixture_generator':{'version':run([gen,'-version']).decode().splitlines()[0],'sha256':sha(gen.read_bytes())},'cases':cases,'passed':sum(c['result']=='PASS' for c in cases),'total':len(cases)},indent=2))
    return 0 if all(c['result']=='PASS' for c in cases) else 1
if __name__=='__main__':sys.exit(main())
