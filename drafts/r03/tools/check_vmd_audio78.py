#!/usr/bin/env python3
"""Authored authentic VMD file structures, precise pinned audio packet comparisons."""
import argparse,random,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def frame(ch,n,pat,j,r):
 a=[r.randint(-32768,32767) for _ in range(ch)]
 if pat=='anchor':a=[1234,-2345][:ch]
 if pat=='clip':a=[32760,-32760][:ch]
 d=struct.pack('<'+'h'*ch,*a)
 if pat=='sweep':d+=bytes((i+j*17)%256 for i in range((n-1)*ch))
 elif pat=='clip':d+=bytes([127 if ch==1 or i%2==0 else 255 for i in range((n-1)*ch)])
 elif pat=='isolation':d+=bytes(0 if ch==2 and i%2 else r.randrange(256) for i in range((n-1)*ch))
 else:d+=r.randbytes((n-1)*ch)
 rec=bytearray(16);rec[0]=1;rec[6]=1;struct.pack_into('<I',rec,2,len(d))
 return bytes(rec)+d

def vmd(rate,ch,n,packets):
 hdr=bytearray(816);count=len(packets);offset=816+22*count
 struct.pack_into('<H',hdr,0,814);struct.pack_into('<H',hdr,6,count);struct.pack_into('<hh',hdr,12,16,16);struct.pack_into('<H',hdr,16,0x1000);struct.pack_into('<H',hdr,18,1);struct.pack_into('<I',hdr,20,offset)
 struct.pack_into('<HhHHI',hdr,804,rate,-(n*ch),count,0x8000 if ch==2 else 0,816)
 toc=bytearray()
 for p in packets:
  toc.extend(struct.pack('<HI',0,offset));offset+=len(p)-16
 return bytes(hdr)+bytes(toc)+b''.join(p[:16] for p in packets)+b''.join(p[16:] for p in packets)

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 for rate in [22050,32000,44100,48000]:
  for ch in [1,2]:
   for pat,n,repeat in [('anchor',1,3),('sweep',257,2),('noise',123,5),('clip',75,4),('isolation',83,3),('bound',(4096-16)//ch-1,2)]:
    r=random.Random(13790+rate+ch+n);packets=[frame(ch,n,pat,j,r) for j in range(repeat)]
    f=vmd(rate,ch,n,packets)
    j=json.loads(run([fp,'-v','error','-f','vmd','-show_packets','-show_streams','-show_data','-select_streams','a:0','-of','json','pipe:0'],f))
    s=j['streams'][0]
    need(s['codec_name']=='vmdaudio' and s['sample_fmt']=='s16' and int(s['sample_rate'])==rate and s['channels']==ch,'reference VMD stream identity')
    need([hexdump(pkt['data']) for pkt in j['packets']]==packets,'reference exact packet identity')
    ref=run([ff,'-v','error','-f','vmd','-i','pipe:0','-map','0:a:0','-c:a','pcm_s16le','-f','s16le','pipe:1'],f)
    need(len(ref)==n*ch*repeat*2,'reference PCM extent')
    wire=b''.join(struct.pack('<H',len(x))+x for x in packets)
    dec=run([fm,'vmd-audio-decode78',rate,ch,-17],wire)
    need(dec==ref,f'native VMD mismatch {rate=} {pat=} {ch=}')
    cases.append(dict(rate=rate,channels=ch,pattern=pat,samples_per_packet=n,reference_packets=repeat,scalar_samples=len(ref)//2,wire_sha=sha(wire),pcm_sha=sha(ref)))
 def pack(b):return struct.pack('<H',len(b))+b
 valid=frame(1,4,'anchor',0,random.Random(1));bad=bytearray(valid);bad[6]=2;badlen=bytearray(valid);badlen[2]=0
 badcases=[('empty',22050,1,0,b''),('truncated-prefix',22050,1,0,b'\0'),('truncated-packet',22050,1,0,b'\x08\0abc'),('empty-packet',22050,1,0,pack(b'')),('short-header',22050,1,0,pack(bytes(15))),('missing-anchor',22050,2,0,pack(valid[:16])),('bad-flag',22050,1,0,pack(bytes(bad))),('bad-length',22050,1,0,pack(bytes(badlen))),('oversize-packet',22050,1,0,pack(frame(1,4096,'noise',0,random.Random(3)))),('unsupported-channel',22050,3,0,pack(valid)),('unsupported-clock',8000,1,0,pack(valid)),('clock-overflow',22050,1,2**63-2,pack(valid)),('oversized-fixture',22050,1,0,bytes(65537)),('bad-trailing-packet',22050,1,0,pack(valid)+b'\0')]
 for label,rate,ch,pts,wire in badcases:
  q=subprocess.run([fm,'vmd-audio-decode78',str(rate),str(ch),str(pts)],input=wire,capture_output=True,timeout=60)
  need(q.returncode!=0 and not q.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='VMD normal type-1 audio packets, 16-bit DPCM mono and old stereo, 22.05/32/44.1/48kHz; no VMD demux or encoder',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
