#!/usr/bin/env python3
"""Full 4096-frame, four-bit native SWF ADPCM versus FFmpeg9.1 (FLV test transport only)."""
import argparse,json,math,struct,subprocess
from pathlib import Path
from check_pcm_wire13 import digest,run

def audio_packets(blob):
    assert blob[:3]==b'FLV'
    p=int.from_bytes(blob[5:9],'big')+4; packets=[]
    while p<len(blob):
        n=int.from_bytes(blob[p+1:p+4],'big'); end=p+11+n
        assert end+4<=len(blob) and int.from_bytes(blob[end:end+4],'big')==11+n
        if blob[p]==8:
            assert blob[p+11]>>4==1;packets.append(blob[p+12:end])
        p=end+4
    assert p==len(blob)
    return packets

def transport(q,rate,ch):
    head=b'FLV\x01\x04\x00\x00\x00\x09'+bytes(4)
    payload=bytes([0x12|({11025:1,22050:2,44100:3}[rate]<<2)|(ch-1)])+q
    return head+b'\x08'+len(payload).to_bytes(3,'big')+bytes(7)+payload+(11+len(payload)).to_bytes(4,'big')

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for key in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+key,type=Path,required=True);p.add_argument('--'+key+'-sha',required=True)
    o=p.parse_args();fm,ff,fp=(getattr(o,k).resolve() for k in ('candidate','ffmpeg','ffprobe'))
    for k,b in [('candidate',fm),('ffmpeg',ff),('ffprobe',fp)]:
        assert digest(b.read_bytes())==getattr(o,k+'_sha')
        if k!='candidate':assert run([b,'-version']).startswith((k+' version 9.1 ').encode())
    cases=[]; rejected=[]
    for rate in (11025,22050,44100):
        for ch in (1,2):
            for pat in ('constant','tone','chirp'):
                pcm=[int((1000 if c==0 else -1700) if pat=='constant' else 14000*math.sin(2*math.pi*(i*(440+137*c)/rate+(i*i*0.000003 if pat=='chirp' else 0)))) for i in range(4096) for c in range(ch)]
                raw=struct.pack('<'+'h'*len(pcm),*pcm)
                packets=audio_packets(run([ff,'-v','error','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:','-c:a','adpcm_swf','-f','flv','pipe:'],raw));assert len(packets)==1
                q=packets[0]; expected=run([ff,'-v','error','-f','flv','-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:'],transport(q,rate,ch))
                actual=run([fm,'decode','adpcm_swf',rate,ch],q); assert actual==expected and len(actual)==len(raw),(rate,ch,pat,'decode')
                encoded=run([fm,'encode','adpcm_swf',rate,ch],raw); dec=run([ff,'-v','error','-f','flv','-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:'],transport(encoded,rate,ch))
                assert dec==run([fm,'decode','adpcm_swf',rate,ch],encoded) and len(dec)==len(raw),(rate,ch,pat,'crossread')
                values=struct.unpack('<'+'h'*len(pcm),dec);err=math.sqrt(sum((a-b)**2 for a,b in zip(pcm,values))/len(pcm));assert err<1000 and list(values[:ch])==pcm[:ch],(rate,ch,pat,err)
                if pat=='constant': assert err==0
                cases.append(dict(rate=rate,channels=ch,pattern=pat,frames=4096,pcm_sha=digest(actual),native_decoded_sha=digest(dec),rms=err))
            for label,b in [('truncated',q[:-1]),('padding',q[:-1]+bytes([q[-1]|1])),('wrong_bits',bytes([q[0]&0x3f])+q[1:]),('extra',q+b'\x00')]:
                r=subprocess.run([fm,'decode','adpcm_swf',str(rate),str(ch)],input=b,capture_output=True,timeout=30);assert r.returncode and not r.stdout;rejected.append([rate,ch,label])
            r=subprocess.run([fm,'encode','adpcm_swf',str(rate),str(ch)],input=raw[:-2*ch],capture_output=True,timeout=30);assert r.returncode and not r.stdout;rejected.append([rate,ch,'short_pcm'])
    print(json.dumps(dict(profile='SWF four-bit independently anchored full group',cases=cases,rejected=rejected,candidate=o.candidate_sha,ffmpeg=o.ffmpeg_sha,ffprobe=o.ffprobe_sha),indent=2))
if __name__=='__main__':main()
