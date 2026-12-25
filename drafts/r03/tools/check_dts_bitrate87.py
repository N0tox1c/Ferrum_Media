#!/usr/bin/env python3
"""DTS Core lower fixed nominal bitrates: native E/D, strict source and independent FFmpeg crossread."""
import argparse,hashlib,json,math,random,struct,subprocess,concurrent.futures,itertools
from pathlib import Path

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for n in ('candidate','ffmpeg','ffprobe','candidate-sha','ffmpeg-sha','ffprobe-sha'):p.add_argument('--'+n,required=True)
 a=p.parse_args()
 for v,h in [(a.candidate,a.candidate_sha),(a.ffmpeg,a.ffmpeg_sha),(a.ffprobe,a.ffprobe_sha)]:assert hashlib.sha256(Path(v).read_bytes()).hexdigest()==h
 def run(c,b=b''):
  r=subprocess.run(c,input=b,capture_output=True,timeout=60)
  if r.returncode:raise RuntimeError((c,r.stderr.decode(errors='replace')))
  return r.stdout
 for key in ('ffmpeg','ffprobe'):assert run([getattr(a,key),'-version']).startswith((key+' version 9.1 ').encode())
 def s32(x):return struct.unpack('<'+'i'*(len(x)//4),x)
 def pcm(ch,mode,n,rate):
  r=random.Random(23);v=[0]*ch;b=[]
  for i in range(n):
   for j in range(ch):
    if mode=='silence':x=0
    elif mode=='impulse':x=((-1)**j*(2**28-j*2**24)) if i%1024==333+j*101 else 0
    else:
     v[j]=(v[j]*45 + r.randrange(-2**30,2**30)*3)//48 if 512<=i<n-512 else 0;x=v[j]
    if ch==6 and j==3 and mode!='silence':x=round((2**26)*math.sin(2*math.pi*53*i/rate)*(min(1,i/1024,(n-1-i)/1024)))
    b.append(x)
  return struct.pack('<'+'i'*len(b),*b)
 def oracle(w,rate,ch,layout,br):
  s=json.loads(run([a.ffprobe,'-v','error','-f','dts','-show_streams','-of','json','-'],w))['streams'][0];assert s['codec_name']=='dts' and int(s['channels'])==ch and int(s['sample_rate'])==rate and int(s['bit_rate'])==br and s['channel_layout']==layout and s['profile']=='DTS',(rate,ch,s)
  return run([a.ffmpeg,'-v','error','-f','dts','-i','-','-acodec','pcm_s32le','-f','s32le','-'],w)
 def metric(y,z,ch):
  assert len(y)==len(z);peak=max(abs(i-k) for i,k in zip(y,z));rel=max(math.sqrt(sum((i-k)**2 for i,k in zip(y[c::ch],z[c::ch]))/sum(i*i for i in y[c::ch])) if any(y[c::ch]) else 0 for c in range(ch));assert peak<=8192 and rel<=0.0001,(peak,rel);return peak,rel
 def reject(cmd,b,label):
  r=subprocess.run(cmd,input=b,capture_output=True,timeout=60);assert r.returncode and not r.stdout,(label,cmd);return label
 def check(item):
  rate,ch,br=item;layout={1:'mono',2:'stereo',3:'3.0',4:'quad(side)',5:'5.0(side)',6:'5.1(side)'}[ch];size=(br*64//rate)&~1;foreign_size=((br*64+rate*4-1)//(rate*4))*4;cases=[];rejected=[]
  enc=[a.candidate,'dts-bitrate-encode87',str(rate),str(ch),str(br),'-512'];dec=[a.candidate,'dts-bitrate-decode87',str(rate),str(ch),str(br),'-512']
  for mode,n in [('silence',512),('silence',6144),('noise',6144),('impulse',6144)]+([('noise',15360)] if ch==6 else []):
   raw=pcm(ch,mode,n,rate);w=run(enc,raw);assert len(w)==n//512*size and all(w[i:i+4]==b'\x7f\xfe\x80\x01' for i in range(0,len(w),size));ref=oracle(w,rate,ch,layout,br);native=run(dec,w);assert len(ref)==len(native)==len(raw);x,y,z=s32(raw),s32(ref),s32(native);snr=[]
   for j in range(ch):
    xx,yy=x[j::ch],y[j::ch];sig=sum(i*i for i in xx);err=sum((i-k)**2 for i,k in zip(xx,yy))
    if mode=='silence':assert sig==0 and err==0
    else:
     assert sig>0 and err>0;db=10*math.log10(sig/err);assert db>= (25 if ch==6 and j==3 else 40 if mode=='noise' else 30),(rate,ch,mode,j,db);snr.append(db)
   peak,rel=metric(y,z,ch);cases.append(dict(rate=rate,channels=ch,bitrate=br,mode=mode,samples=n,coded_bytes=len(w),frame_bytes=size,snr_db=snr,native_max_abs_s32=peak,native_relative_rms=rel))
   if mode=='noise' and n==6144:
    foreign=run([a.ffmpeg,'-v','error','-f','s32le','-ar',str(rate),'-ac',str(ch),'-channel_layout',layout,'-i','-','-strict','-2','-c:a','dca','-b:a',str(br),'-f','dts','-'],raw)
    if ch==3:
     fs=json.loads(run([a.ffprobe,'-v','error','-f','dts','-show_streams','-of','json','-'],foreign))['streams'][0];assert fs['channels']==2 and fs['channel_layout']=='stereo';rejected.append([rate,ch,br,reject(dec,foreign,'foreign-layout-conversion')])
    else:
     assert len(foreign)==n//512*foreign_size,(rate,ch,len(foreign),foreign_size);fpcm=oracle(foreign,rate,ch,layout,br);our=run(dec,foreign);assert len(fpcm)==len(our)==len(raw);peak2,rel2=metric(s32(fpcm),s32(our),ch);cases.append(dict(rate=rate,channels=ch,bitrate=br,mode='foreign_decode',samples=n,frame_bytes=foreign_size,native_max_abs_s32=peak2,native_relative_rms=rel2))
    # FSIZE bit field starts at bit46, 14-bit size-minus-one. Reject
    # an unqualified size even if the remaining packet bytes exist.
    wrong=bytearray(w);v=size+5
    for k in range(14):
     pos=46+k;wrong[pos//8]=(wrong[pos//8]&~(1<<(7-pos%8)))|(((v>>(13-k))&1)<<(7-pos%8))
    other=640000 if br==512000 else 512000 if br==640000 else 1024000 if br==768000 else 768000
    for label,b,cmd in [('truncated',w[:-1],dec),('magic',b'\0'+w[1:],dec),('wrong_clock',w,[a.candidate,'dts-bitrate-decode87',str(11025 if rate!=11025 else 8000),str(ch),str(br),'0']),('wrong_extent',bytes(wrong),dec),('partial',raw[:-4],enc),('rate',raw,[a.candidate,'dts-bitrate-encode87','24001',str(ch),str(br),'0']),('channel',raw,[a.candidate,'dts-bitrate-encode87',str(rate),'7',str(br),'0']),('wrong_bitrate',w,[a.candidate,'dts-bitrate-decode87',str(rate),str(ch),str(other),'0']),('unsupported_bitrate',raw,[a.candidate,'dts-bitrate-encode87',str(rate),str(ch),'1000000','0']),('legacy-decode',w,[a.candidate,'dts-decode',str(rate),str(ch),'0']),('clock-overflow',raw,[a.candidate,'dts-bitrate-encode87',str(rate),str(ch),str(br),str(2**63-2)])]:rejected.append([rate,ch,br,reject(cmd,b,label)])
  return cases,rejected
 rates=(8000,11025,12000,16000,22050,24000,32000,44100,48000)
 attempted=list(itertools.product(rates,(1,2),(512000,640000)))+list(itertools.product(rates,(3,4,5),(768000,1024000)))+list(itertools.product((22050,24000,32000,44100,48000),(6,),(768000,1024000)))
 def admitted(x):
  rate,ch,br=x
  return (ch==1 or ch==2 and (br==640000 or rate<=32000) or ch==3 and (br==1024000 or rate<=32000) or ch==4 and rate<=(24000 if br==768000 else 32000) or ch==5 and rate<=(22050 if br==768000 else 24000) or ch==6 and (rate==22050 or rate==24000 and br==1024000))
 jobs=[x for x in attempted if admitted(x)];cases=[];rejected=[]
 with concurrent.futures.ThreadPoolExecutor(max_workers=4) as ex:
  for c,r in ex.map(check,jobs):cases.extend(c);rejected.extend(r)
 for rate,ch,br in attempted:
  if not admitted((rate,ch,br)):
   cmd=[a.candidate,'dts-bitrate-encode87',str(rate),str(ch),str(br),'0'];rejected.append([rate,ch,br,reject(cmd,bytes(512*ch*4),'unqualified-lower-bitrate-E')])
 # Existing nominal rate must continue to use original capability profile.
 for rate,ch,br in ((48000,1,768000),(48000,2,768000),(48000,5,1536000),(16000,6,1024000)):
  cmd=[a.candidate,'dts-bitrate-encode87',str(rate),str(ch),str(br),'0'];rejected.append([rate,ch,br,reject(cmd,bytes(512*ch*4),'unsupported-named-lower-profile')])
 print(json.dumps(dict(profile='77 exact lower fixed DTS bitrate profiles, floor-even native and ceil4 foreign extents. 23 attempted profile source quality failures excluded. Foreign DCA 3.0 converts stereo; otherwise same-profile foreign D. No arbitrary bitrate claim.',cases=cases,rejected=rejected,candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha)))
if __name__=='__main__':main()
