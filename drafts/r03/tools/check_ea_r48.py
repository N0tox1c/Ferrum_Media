#!/usr/bin/env python3
"""Authored bounded EA R1/R2/R3 ADPCM, explicit FFmpeg9.1 decoder override, not a container."""
import argparse,random,tempfile,json,subprocess,re,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump
def packet(mode,ch,groups,pattern,r,idx=0,padded=False):
 end='>' if mode==3 else '<'
 planes=[]
 for lane in range(ch):
  a=bytearray(struct.pack('<hh',r.randrange(-32768,32768),r.randrange(-32768,32768)) if mode==1 else b'')
  for i in range(groups):
   if pattern=='persist':
    # End the first packet at nonzero predictor; next packet begins
    # with zero-coded residual but nonzero filter to expose history.
    if idx==0:f,s,body=0,0,bytes([0x77 if lane==0 else 0x88]*14)
    else:f,s,body=1,15,bytes(14)
   elif pattern=='sweep':
    f,s=(i//16+lane)%4,i%16
    body=r.randbytes(14)
   elif pattern=='edges':
    f,s=(i+lane)%4,(i//4)%16
    body=bytes((0x77,0x88,0x08,0xf0,0x0f,0x80)[(j+i+lane)%6] for j in range(14))
   else:f,s,body=2,12,r.randbytes(14)
   a.append(f<<4|s);a.extend(body)
  planes.append(a)
 b=struct.pack(end+'I'*(1+ch),groups*28,*[i*len(planes[0]) for i in range(ch)])+b''.join(planes)
 return b.ljust(4096,b'\0') if padded else b
def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 with tempfile.TemporaryDirectory() as td:
  f=Path(td)/'authored.u8'
  for rate in (8000,16000,22050,32000,44100,48000):
   for mode in (1,2,3):
    for ch in (1,2):
     end='>' if mode==3 else '<';r=random.Random(13790+rate+mode+ch)
     max_groups=(4096-4*(1+ch)-(4 if mode==1 else 0)*ch)//(15*ch)
     for pattern,groups,pkt_count,padded in [('one',1,1,False),('sweep',64,1,False),('edges',128,1,False),('persist',max_groups,2,True)]:
      wire=b''.join(packet(mode,ch,groups,pattern,r,i,padded) for i in range(pkt_count));psize=len(wire)//pkt_count
      f.write_bytes(wire);opts=['-f','u8','-sample_rate',rate,'-ch_layout','mono' if ch==1 else 'stereo']
      j=json.loads(run([fp,'-v','error',*opts,'-show_packets','-show_streams','-show_data','-of','json',f]))
      info=j['streams'][0];need(info['codec_name']=='pcm_u8' and int(info['sample_rate'])==rate and info['channels']==ch and b''.join(hexdump(pkt['data']) for pkt in j['packets'])==wire,'raw oracle carrier mismatch')
      q=subprocess.run([ff,'-v','debug','-debug_ts',*map(str,opts),'-c:a',f'adpcm_ea_r{mode}','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'],capture_output=True,timeout=60)
      need(q.returncode==0 and f'adpcm_ea_r{mode}'.encode() in q.stderr,'actual EA R decoder not confirmed')
      packets=len(re.findall(rb'demuxer ->[^\n]*? duration:',q.stderr));need(packets==pkt_count,'actual reference packet count')
      ref=q.stdout;need(len(ref)==2*groups*28*ch*pkt_count,'reference PCM extent')
      dec=run([fm,'ea-r-decode48',mode,rate,ch,-3,psize],wire)
      need(dec==ref,f'native decode mismatch {rate=} {pattern=} {mode=} {ch=}')
      if padded:
       exact=4*(1+ch)+((4 if mode==1 else 0)+groups*15)*ch
       stripped=b''.join(wire[i:i+exact] for i in range(0,len(wire),psize))
       need(run([fm,'ea-r-decode48',mode,rate,ch,-3,exact],stripped)==ref,'strict short packet differs from canonical zero padding')
      cases.append(dict(rate=rate,mode=mode,channels=ch,pattern=pattern,reference_packets=packets,groups=groups,scalar_samples=len(ref)//2,wire_sha=sha(wire),pcm_sha=sha(ref)))
     good=packet(mode,ch,1,'one',r);bad_filter=bytearray(good);bad_filter[4*(1+ch)+(4 if mode==1 else 0)]=0xee
     bad_offset=bytearray(good);bad_offset[4:8]=struct.pack(end+'I',1)
     bad_count=bytearray(good);bad_count[:4]=struct.pack(end+'I',29)
     bad_padding=bytearray(packet(mode,ch,max_groups,'edges',r,padded=True));bad_padding[-1]=1
     malformed=[('wrong-mode',(4,rate,ch,0,len(good)),good),('wrong-channels',(mode,rate,3,0,len(good)),good),('unsupported-rate',(mode,rate+1,ch,0,len(good)),good),('clock-overflow',(mode,rate,ch,2**63-1,len(good)),good),('packet-zero',(mode,rate,ch,0,0),good),('packet-oversized',(mode,rate,ch,0,4097),good),('fixture-oversized',(mode,rate,ch,0,4096),bytes(65537)),('empty',(mode,rate,ch,0,len(good)),b''),('truncated',(mode,rate,ch,0,len(good)),good[:-1]),('bad-count',(mode,rate,ch,0,len(good)),bad_count),('bad-offset',(mode,rate,ch,0,len(good)),bad_offset),('bad-filter',(mode,rate,ch,0,len(good)),bad_filter),('bad-padding',(mode,rate,ch,0,4096),bad_padding),('trailing-byte',(mode,rate,ch,0,len(good)+1),good+b'\0')]
     for label,v,data in malformed:
      q=subprocess.run([fm,'ea-r-decode48',*map(str,v)],input=data,capture_output=True,timeout=60)
      need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,mode,ch,label])
 print(json.dumps(dict(profile='EA R1/R2/R3 mono/stereo canonical channel offsets, R1 anchor, R2/R3 persistent, no PCM escape/container',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
