#!/usr/bin/env python3
"""Independent synthetic DSD impulse/reset and packed/planar cross-decode oracle."""
import argparse,random,json,subprocess,struct,math
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def chunk(k,b):return k+struct.pack('>Q',len(b))+b+(b'\0' if len(b)%2 else b'')
def dff(raw,ch,rate):
 labels=b'SLFTSRGT' if ch==2 else b'C   '
 return chunk(b'FRM8',b'DSD '+chunk(b'FVER',bytes.fromhex('01050000'))+chunk(b'PROP',b'SND '+chunk(b'FS  ',struct.pack('>I',rate*8))+chunk(b'CHNL',struct.pack('>H',ch)+labels)+chunk(b'CMPR',b'DSD \x03DSD'))+chunk(b'DSD ',raw))
def dsf(raw,ch,rate,bits):
 data=b'data'+struct.pack('<Q',12+len(raw))+raw
 fmt=b'fmt '+struct.pack('<Q6IQ2I',52,1,0,1 if ch==1 else 2,ch,rate*8,bits,len(raw)//ch*8,4096,0)
 return b'DSD '+struct.pack('<QQQ',28,28+len(fmt)+len(data),0)+fmt+data
def vals(b):return struct.unpack('<%df'%(len(b)//4),b)
def pack(b):return struct.pack('<H',len(b))+b
def partition(lanes,planar,sizes):
 ret=[];pos=0
 for n in sizes:
  part=[x[pos:pos+n] for x in lanes]
  raw=b''.join(part) if planar else bytes(v for pair in zip(*part) for v in pair)
  ret.append(raw);pos+=n
 need(pos==len(lanes[0]),'partition extent')
 return ret
def metric(a,b):
 need(len(a)==len(b) and len(a)>0,'PCM extent');a,b=vals(a),vals(b)
 need(all(math.isfinite(x) for x in a+b),'nonfinite PCM')
 d=[abs(x-y) for x,y in zip(a,b)];mx=max(d);rms=math.sqrt(sum(x*x for x in d)/len(d))
 need(mx<=3e-7 and rms<=1e-7,f'DSD response mismatch {mx=} {rms=}')
 return dict(max_abs=mx,rms=rms)
def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 def native(codec,rate,ch,blocks):return run([fm,'dsd-decode84',codec,rate,ch,-17],b''.join(map(pack,blocks)))
 cases=[];rejected=[]
 for codec in ('dsd_msbf','dsd_lsbf','dsd_msbf_planar','dsd_lsbf_planar'):
  planar=codec.endswith('_planar');lsb=codec.startswith('dsd_lsbf')
  for rate in [352800,705600]:
   for ch in [1,2]:
    for pat in ['noise','step','alternating','isolate']:
     n=8192;rng=random.Random(13790+rate+ch)
     lanes=[rng.randbytes(n) if pat=='noise' or (pat=='isolate' and c==0) else
            bytes([0x00])*2048+bytes([0xff])*4096+bytes([0x00])*2048 if pat=='step' else
            bytes([0x69 if c==0 else 0x96])*n if pat=='alternating' else bytes([0x96])*n for c in range(ch)]
     file_blocks=partition(lanes,planar,[4096,4096]);wire=b''.join(file_blocks)
     source=dsf(wire,ch,rate,1 if lsb else 8) if planar else dff(wire,ch,rate)
     fmt='dsf' if planar else 'iff';forced=['-c:a',codec] if lsb and not planar else []
     j=json.loads(run([fp,'-v','error','-f',fmt,'-show_streams','-show_packets','-show_data','-of','json','pipe:0'],source));s=j['streams'][0]
     expected_codec='dsd_msbf' if lsb and not planar else codec
     need(s['codec_name']==expected_codec and int(s['sample_rate'])==rate and s['channels']==ch,'oracle codec identity')
     need(b''.join(hexdump(q['data']) for q in j['packets'])==wire,'oracle packet identity')
     ref=run([ff,'-v','error','-xerror','-f',fmt,*forced,'-i','pipe:0','-c:a','pcm_f32le','-f','f32le','pipe:1'],source)
     need(len(ref)==n*ch*4,'reference sample extent')
     out=native(codec,rate,ch,file_blocks)
     # State and lane order must survive differently sized packet partitions.
     split=partition(lanes,planar,[1,7,31,1024,3033,4096]);out2=native(codec,rate,ch,split)
     need(out==out2,'packet split changed PCM')
     met=metric(ref,out)
     warm=metric(ref[:12*ch*4],out[:12*ch*4])
     cases.append(dict(codec=codec,rate=rate,channels=ch,pattern=pat,samples_per_channel=n,scalar_samples=n*ch,oracle_forced_decoder=bool(forced),wire_sha=sha(wire),pcm_sha=sha(out),startup=warm,**met))
 # Re-derive functional impulse taps from a balanced baseline, no warm-up crop
 # in quality comparisons; this independent numeric check uses all 96 phases.
 base=bytearray([0x69]*100);rate=352800;codec='dsd_msbf'
 ref0=run([ff,'-v','error','-f','iff','-i','pipe:0','-c:a','pcm_f32le','-f','f32le','pipe:1'],dff(base,1,rate))
 out0=native(codec,rate,1,[base]);metric(ref0,out0)
 for bit in range(8):
  z=base.copy();z[32]^=1<<bit
  ref=run([ff,'-v','error','-f','iff','-i','pipe:0','-c:a','pcm_f32le','-f','f32le','pipe:1'],dff(z,1,rate))
  out=native(codec,rate,1,[z]);met=metric(ref,out)
  a0,a1=vals(ref0),vals(ref);b0,b1=vals(out0),vals(out)
  need(max(abs((a1[i]-a0[i])-(b1[i]-b0[i])) for i in range(100))<=6e-7,'impulse response drift')
  cases.append(dict(codec=codec,rate=rate,channels=1,pattern=f'impulse-bit-{bit}',samples_per_channel=100,scalar_samples=100,wire_sha=sha(z),pcm_sha=sha(out),**met))
 b=pack(bytes(16))
 bad=[('empty',codec,rate,1,0,b''),('truncated-prefix',codec,rate,1,0,b'x'),('truncated-block',codec,rate,1,0,b[:-1]),('empty-packet',codec,rate,1,0,pack(b'')),('partial-stereo',codec,rate,2,0,pack(bytes(3))),('oversized-packet',codec,rate,1,0,pack(bytes(4097))),('unknown-codec','dsd',rate,1,0,b),('rate',codec,44100,1,0,b),('channels',codec,rate,3,0,b),('clock-overflow',codec,rate,1,2**63-2,b),('trailing',codec,rate,1,0,b+b'x'),('oversized-fixture',codec,rate,1,0,bytes(256*1024+1))]
 for label,c,rate,ch,t,data in bad:
  res=subprocess.run([fm,'dsd-decode84',c,str(rate),str(ch),str(t)],input=data,capture_output=True,timeout=60)
  need(res.returncode!=0 and not res.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='DSD64/128 mono/stereo both bit orders packed/planar 96-tap FIR, no full DSD container/encoder/parity claim; float tolerance abs3e-7 RMS1e-7 incl startup',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
