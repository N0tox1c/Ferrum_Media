#!/usr/bin/env python3
"""Real libopus packets, repacketized framing, compared against pinned FFmpeg 9.1 native decoder/packet metadata."""
import argparse,json,struct,tempfile,subprocess,random
from pathlib import Path
from check_opus09 import sha,need,run,packets,page

def generate(gen,ch,ms,app,bitrate,bandwidth=None):
    rng=random.Random(ch*812+bitrate)
    raw=struct.pack('<'+'h'*(ch*5760),*(rng.randrange(-18000,18001) for _ in range(ch*5760)))
    args=[gen,'-v','error','-f','s16le','-ar',48000,'-ac',ch,'-i','pipe:','-c:a','libopus','-application',app,
        '-frame_duration',ms,'-b:a',bitrate,'-vbr','off']
    if bandwidth:args+=['-cutoff',bandwidth]
    return packets(run(args+['-f','ogg','pipe:'],raw))[2:]
def enc_size(n):
    if n<252:return bytes([n])
    a=252+(n&3);return bytes([a,(n-a)//4])
def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for name in ('candidate','ffmpeg','ffprobe'):
        parser.add_argument('--'+name,required=True,type=Path);parser.add_argument('--'+name+'-sha',required=True)
    parser.add_argument('--fixture-generator',required=True,type=Path);parser.add_argument('--fixture-generator-sha',required=True)
    opt=parser.parse_args();fm,ff,fp,gen=(getattr(opt,n).resolve() for n in ('candidate','ffmpeg','ffprobe','fixture_generator'))
    for b,n in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe'),(gen,'fixture_generator')):
        need(sha(b.read_bytes())==getattr(opt,n+'_sha'),'pin mismatch')
        if n in ('ffmpeg','ffprobe'):need(run([b,'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference')
    cases=[];seen=set();configs=set();rejected=[]
    with tempfile.TemporaryDirectory() as td:
        carrier=Path(td)/'sample.ogg'
        def compare(label,ch,qs,known_samples):
            # Real coded payload and framing; an untrimmed Ogg test carrier
            # with no pre-skip/gain. All sample counts are coded, not audible.
            head=b'OpusHead'+bytes([1,ch])+struct.pack('<HIhB',0,48000,0,0)
            tags=b'OpusTags'+struct.pack('<II',0,0)
            # Known sample duration inferred independently from generation or
            # number of real source packets in repack; oracle must confirm.
            blob=page(head,0,0,2)+page(tags,1,0,0)
            for i,q in enumerate(qs):blob+=page(q,i+2,(i+1)*known_samples,4 if i==len(qs)-1 else 0)
            carrier.write_bytes(blob)
            meta=json.loads(run([fp,'-v','error','-f','ogg','-show_packets','-show_streams','-of','json',carrier]))
            frames=json.loads(run([fp,'-v','error','-f','ogg','-show_frames','-show_entries','frame=nb_samples','-of','json',carrier]))['frames']
            need(len(meta['packets'])==len(qs) and sum(int(f['nb_samples']) for f in frames)==len(qs)*known_samples,f'unexpected packet/decoded frame count {label=} {ch=} {len(meta["packets"])=} {len(qs)=} {len(frames)=}')
            need(meta['streams'][0]['time_base']=='1/48000','wrong reference timebase')
            inp=bytearray();expect=[];pts=-123
            for i,(q,packet) in enumerate(zip(qs,meta['packets'])):
                n=int(packet['duration']);need(n==known_samples and int(packet['size'])==len(q),'reference duration/size')
                # Caller may use unknown/trimmed duration. Preserve precisely.
                d=[n,n-1,-2**63][i%3];t=pts if i%3!=2 else -2**63
                inp+=struct.pack('>qqI',t,d,len(q))+q
                expect.append((t,d,n,q));pts+=n
            out=run([fm,'opus-parse'],inp);pos=0;counts=[]
            for t,d,n,q in expect:
                tt,dd,size,samples,count,stereo,toc=struct.unpack_from('>qqIHBBB',out,pos);pos+=25
                need((tt,dd,size,samples,stereo,toc)==(t,d,len(q),n,(q[0]>>2)&1,q[0]),'parsed descriptor mismatch')
                expected_count=(1 if q[0]&3==0 else 2 if q[0]&3!=3 else q[1]&63)
                need(count==expected_count and out[pos:pos+size]==q,'payload/frame count mismatch');pos+=size
                counts.append(count);seen.add(q[0]&3);configs.add(q[0]>>3)
            need(pos==len(out),'trailing fixture output')
            cases.append(dict(label=label,ch=ch,samples=known_samples,packets=len(qs),counts=counts,toc_codes=sorted({q[0]&3 for q in qs}),toc_configs=sorted({q[0]>>3 for q in qs}),record_sha256=sha(out)))
        for ch in (1,2):
            for ms in (2.5,5,10,20,40,60):
                qs=generate(gen,ch,ms,'lowdelay',128000*ch)
                compare('CELT_'+str(ms),ch,qs[:3],int(ms*48))
            # SILK and hybrid profiles from actual low-bitrate voice-oriented use.
            for cutoff,bps,label in [(4000,16000,'SILK_NB'),(8000,24000,'SILK_WB'),(12000,40000,'hybrid')]:
                qs=generate(gen,ch,20,'voip',bps*ch,cutoff)
                compare(label,ch,qs[:3],960)
            a=generate(gen,ch,20,'lowdelay',128000*ch)[:3]
            b=generate(gen,ch,20,'lowdelay',192000*ch)[:3]
            base=a[0][0]&0xfc
            need(all(q[0]==base for q in a+b),'repacket source config')
            a=[q[1:] for q in a];b=[q[1:] for q in b]
            need(len(a[0])==len(a[1]) and len(a[0])!=len(b[0]),'repacket sizes')
            q1=bytes([base|1])+a[0]+a[1]
            q2=bytes([base|2])+enc_size(len(a[0]))+a[0]+b[0]
            q3c=bytes([base|3,3])+b''.join(a)
            q3v=bytes([base|3,0xc3,255,1])+enc_size(len(a[0]))+enc_size(len(b[0]))+a[0]+b[0]+a[1]+bytes(255)
            for label,q,n in [('CBR2',q1,1920),('VBR2',q2,1920),('CBR3',q3c,2880),('VBR3_padding255',q3v,2880)]:
                compare(label,ch,[q],n)
        need(seen=={0,1,2,3},'missing actual packet framing code')
        need(any(c<12 for c in configs) and any(12<=c<16 for c in configs) and any(c>=16 for c in configs),'missing actual SILK/hybrid/CELT configuration')
        for label,q in [('empty',b''),('dtx',b'\xf8'),('odd_cbr',b'\xf9\x01'),('short_vbr_size',b'\xfa\xfc'),('vbr_overrun',b'\xfa\x02\x01'),
          ('zero_count',b'\xfb\x00\x01'),('overlong_duration',b'\xfb\x07'+bytes(7)),('padding_overrun',b'\xfb\x41\xff'),('oversized_frame',b'\xf8'+bytes(1276))]:
            r=subprocess.run([fm,'opus-parse'],input=struct.pack('>qqI',0,960,len(q))+q,capture_output=True,timeout=60)
            need(r.returncode!=0 and not r.stdout,'expected rejection '+label);rejected.append(label)
    print(json.dumps(dict(profile='Opus aligned family0 framing codes0..3, no decode or trim',candidate=opt.candidate_sha,ffmpeg=opt.ffmpeg_sha,ffprobe=opt.ffprobe_sha,fixture_generator=opt.fixture_generator_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
