#!/usr/bin/env python3
"""AAC-LC encoder: packet clock, independent FFmpeg9.1 decode and native crossread."""
import argparse,hashlib,json,math,random,struct,subprocess,sys
from pathlib import Path
def sha(x):return hashlib.sha256(x).hexdigest()
def need(x,m):
    if not x:raise ValueError(m)
def run(args,data=None):
    p=subprocess.run(list(map(str,args)),input=data,capture_output=True,timeout=90)
    need(p.returncode==0,f'rc={p.returncode}: {p.stderr[:500]!r}')
    return p.stdout
def packetize(data,rate,ch,origin,n):
    need(len(data)>=6 and data[:4]==b'\0\0\0\x02','bad ASC extent')
    asc=data[4:6];index={96000:0,88200:1,64000:2,48000:3,44100:4,32000:5,24000:6,22050:7,16000:8,12000:9,11025:10,8000:11,7350:12}[rate];need(int.from_bytes(asc,'big')==(2<<11)|(index<<7)|(ch<<3),'wrong ASC')
    pos=6;rows=[];adts=bytearray()
    while pos<len(data):
        need(pos+16<=len(data),'truncated record')
        t,d,size=struct.unpack_from('>qII',data,pos);pos+=16
        need(t==origin-1024+len(rows)*1024 and d==1024,'packet clock/priming mismatch')
        need(0<size<=768*ch and pos+size<=len(data),'invalid AAC unit extent')
        p=data[pos:pos+size];pos+=size;rows.append((t,d,p))
        length=len(p)+7
        adts+=bytes([0xff,0xf1,(1<<6)|(index<<2)|(ch>>2),((ch&3)<<6)|(length>>11),
                      (length>>3)&255,((length&7)<<5)|0x1f,0xfc])+p
    need(len(rows)==n+1,'missing priming/tail count')
    return asc,rows,adts
def signal(rate,ch,n,kind):
    rnd=random.Random(9217+ch)
    y=[]
    for i in range(n*1024):
        for c in range(ch):
            x=.4*math.sin(2*math.pi*(337+c*211)*i/rate)+.16*math.sin(2*math.pi*(997+c*173)*i/rate)
            if kind=='gated':x*=1 if i//(1024+211)%3!=1 else 0
            elif kind=='noise':x=(rnd.random()-.5)*.8 if i//1100%3 else 0
            y.append(x)
    return struct.pack('<'+'f'*len(y),*y)
def metric(expected,actual):
    need(len(expected)==len(actual)>0 and len(expected)%4==0,'PCM extent mismatch')
    values=[(a[0],b[0]) for a,b in zip(struct.iter_unpack('<f',expected),struct.iter_unpack('<f',actual))]
    need(all(math.isfinite(a) and math.isfinite(b) for a,b in values),'nonfinite PCM')
    err=sum((a-b)**2 for a,b in values);energy=sum(a*a for a,b in values)
    return {'scalars':len(values),'snr_db':10*math.log10(max(energy,1e-30)/max(err,1e-30)),'peak_abs':max(abs(a-b) for a,b in values)}
def main():
    pa=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        pa.add_argument('--'+n,type=Path,required=True);pa.add_argument('--'+n+'-sha',required=True)
    a=pa.parse_args();bins={n:getattr(a,n).resolve(strict=True) for n in ('candidate','ffmpeg','ffprobe')}
    pins={n:sha(b.read_bytes()) for n,b in bins.items()}
    for n,v in pins.items():need(v==getattr(a,n+'_sha'),'binary pin mismatch')
    for n in ('ffmpeg','ffprobe'):need(run([bins[n],'-version']).decode().splitlines()[0].startswith(n+' version 9.1 '),'bad oracle version')
    fm,ff,fp=(bins[n] for n in ('candidate','ffmpeg','ffprobe'));cases=[]
    for rate,ch,kind,n,origin in [(48000,1,'tone',8,0),(44100,2,'tone',8,-170),(48000,2,'gated',8,125),(44100,1,'noise',8,0),(48000,2,'noise',8,0)]:
        raw=signal(rate,ch,n,kind)
        data=run([fm,'aac-sequence-encode',rate,ch,origin],raw);asc,rows,adts=packetize(data,rate,ch,origin,n)
        ref=run([ff,'-v','error','-f','aac','-i','pipe:','-c:a','pcm_f32le','-f','f32le','pipe:'],adts)
        want_len=(n+1)*1024*ch*4;need(len(ref)==want_len,'reference AAC coded extent')
        # Compare actual source after explicitly dropping the one priming frame.
        quality=metric(raw,ref[1024*ch*4:])
        native=run([fm,'audio-sequence-decode','aac',rate,ch],data)
        cross=metric(ref,native)
        row={'signal':kind,'rate':rate,'channels':ch,'input_blocks':n,'coded_blocks':len(rows),'coded_bytes':sum(len(p) for _,_,p in rows),
             'quality':quality,'crossread':cross,'asc':asc.hex(),'packet_sequence_sha256':sha(data),'reference_sha256':sha(ref)}
        cases.append(row);print(json.dumps(row),file=sys.stderr)
        need(quality['snr_db']>=22 and quality['peak_abs']<=0.12,'AAC source reconstruction quality below threshold')
        need(cross['snr_db']>=75 and cross['peak_abs']<=0.001,'AAC native vs FFmpeg crossread differs')
    rejected=[]
    for label,rate,ch,data in [('partial',48000,1,bytes(4*1023)),('nonfinite',48000,1,struct.pack('<f',float('nan'))+bytes(4092)),('out_of_range',48000,1,struct.pack('<f',1.125)+bytes(4092)),('bad_rate',8001,1,bytes(4096))]:
        p=subprocess.run([str(fm),'aac-sequence-encode',str(rate),str(ch),'0'],input=data,capture_output=True,timeout=90)
        need(p.returncode!=0 and not p.stdout,f'{label} incorrectly emitted output');rejected.append(label)
    print(json.dumps({'passed':len(cases),'binaries':pins,'cases':cases,'rejected':rejected},indent=2))
if __name__=='__main__':
    try:main()
    except (ValueError,OSError,KeyError,subprocess.TimeoutExpired) as e:
        print(json.dumps({'result':'FAIL','reason':str(e)}));sys.exit(1)
