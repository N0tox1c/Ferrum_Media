#!/usr/bin/env python3
"""Authored bounded classic EA ADPCM, explicit FFmpeg9.1 decoder override, not a container."""
import argparse,random,tempfile,json,subprocess,re,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump
def packet(ch,groups,pattern,r,idx=0,padded=False):
 anchors=[r.randrange(-32768,32768) for _ in range(4)]
 if pattern=='restart':
  anchors=[0,0,0,0] if idx else [18001,-9876,-24000,23456]
 b=bytearray(struct.pack('<Ihhhh',groups*28,*anchors))
 for i in range(groups):
  if pattern=='restart':
   f=(0,0)if idx==0 else(1,1);s=(0,0)if idx==0 else(15,15);body=bytes([0x78 if idx==0 else 0]*(14*ch))
  elif pattern=='sweep':
   f=(i//16%4,(i//16+1)%4);s=(i%16,(i+3)%16);body=r.randbytes(14*ch)
  elif pattern=='edges':
   f=(i%4,(i+1)%4);s=((i//4)%16,(i//4+1)%16);body=bytes((0x77,0x88,0x08,0xf0,0x0f,0x80)[(j+i)%6] for j in range(14*ch))
  else:f,s,body=(2,3),(12,4),r.randbytes(14*ch)
  b.extend(bytes([f[0]<<4|s[0]]) if ch==1 else bytes([f[0]<<4|f[1],s[0]<<4|s[1]]));b.extend(body)
 return bytes(b).ljust(4096,b'\0') if padded else bytes(b)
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
   for ch in (1,2):
    r=random.Random(13790+rate+ch)
    max_groups=(4096-12)//(15*ch)
    for pattern,groups,pkt_count,padded in [('one',1,1,False),('sweep',64,1,False),('edges',128,1,False),('restart',max_groups,2,True)]:
     wire=b''.join(packet(ch,groups,pattern,r,i,padded) for i in range(pkt_count));psize=len(wire)//pkt_count
     f.write_bytes(wire);opts=['-f','u8','-sample_rate',rate,'-ch_layout','mono' if ch==1 else 'stereo']
     j=json.loads(run([fp,'-v','error',*opts,'-show_packets','-show_streams','-show_data','-of','json',f]))
     info=j['streams'][0];need(info['codec_name']=='pcm_u8' and int(info['sample_rate'])==rate and info['channels']==ch and b''.join(hexdump(pkt['data']) for pkt in j['packets'])==wire,'raw oracle carrier mismatch')
     q=subprocess.run([ff,'-v','debug','-debug_ts',*map(str,opts),'-c:a','adpcm_ea','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'],capture_output=True,timeout=60)
     need(q.returncode==0 and b'adpcm_ea' in q.stderr,'actual EA decoder not confirmed')
     packets=len(re.findall(rb'demuxer ->[^\n]*? duration:',q.stderr));need(packets==pkt_count,'actual reference packet count')
     ref=q.stdout;need(len(ref)==2*groups*28*ch*pkt_count,'reference PCM extent')
     dec=run([fm,'ea-decode49',rate,ch,-3,psize],wire)
     need(dec==ref,f'native decode mismatch {rate=} {pattern=} {ch=}')
     if padded:
      exact=12+groups*15*ch
      stripped=b''.join(wire[i:i+exact] for i in range(0,len(wire),psize))
      need(run([fm,'ea-decode49',rate,ch,-3,exact],stripped)==ref,'strict short packet differs from canonical zero padding')
      # Restart must reproduce its independent decoding, not carry history.
      last=stripped[exact:];need(run([fm,'ea-decode49',rate,ch,0,exact],last)==ref[len(ref)//2:],'EA restart changed predictor')
     cases.append(dict(rate=rate,channels=ch,pattern=pattern,reference_packets=packets,groups=groups,scalar_samples=len(ref)//2,wire_sha=sha(wire),pcm_sha=sha(ref)))
    good=packet(ch,1,'one',r);bad_filter=bytearray(good);bad_filter[12]=0xee
    bad_count=bytearray(good);bad_count[:4]=struct.pack('<I',29)
    bad_padding=bytearray(packet(ch,max_groups,'edges',r,padded=True));bad_padding[-1]=1
    malformed=[('wrong-channels',(rate,3,0,len(good)),good),('unsupported-rate',(rate+1,ch,0,len(good)),good),('clock-overflow',(rate,ch,2**63-1,len(good)),good),('packet-zero',(rate,ch,0,0),good),('packet-oversized',(rate,ch,0,4097),good),('fixture-oversized',(rate,ch,0,4096),bytes(65537)),('empty',(rate,ch,0,len(good)),b''),('truncated',(rate,ch,0,len(good)),good[:-1]),('bad-count',(rate,ch,0,len(good)),bad_count),('bad-filter',(rate,ch,0,len(good)),bad_filter),('bad-padding',(rate,ch,0,4096),bad_padding),('trailing-byte',(rate,ch,0,len(good)+1),good+b'\0')]
    for label,v,data in malformed:
     q=subprocess.run([fm,'ea-decode49',*map(str,v)],input=data,capture_output=True,timeout=60)
     need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,ch,label])
 print(json.dumps(dict(profile='Classic EA ADPCM mono/stereo 28-sample groups, independent packet history anchors, no container/encoder',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
