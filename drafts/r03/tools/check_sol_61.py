#!/usr/bin/env python3
"""Authored bounded Sierra SOL payloads, real auto-detected SOL carriers, all three codec tags."""
import argparse,random,json,subprocess,tempfile,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def sol(wire,rate,ch,tag,old=False):
 assert not old or (tag==1 and ch==1)
 return bytes((0x0d if tag==2 else 0x8d,0x0b if old else 0x0c))+b'SOL\0'+struct.pack('<HBI',rate,(5 if tag==3 else 1)+(16 if ch==2 else 0),len(wire))+(b'' if old else b'\0')+wire
def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 with tempfile.TemporaryDirectory() as td:
  f=Path(td)/'authored.sol'
  for rate in (22050,44100):
   for tag in (1,2,3):
    for ch in (1,2):
     pats=[('byte-sweep',256),('paired-deltas',256),('noise',8448//ch),('saturation-recovery',4191),('scale-cooldown',1536)]
     if tag==1 and ch==1:pats.append(('legacy-header',4096))
     for pat,n in pats:
      r=random.Random(13790+rate+ch+tag)
      if pat in ('noise','legacy-header'):planes=[r.randbytes(n) for _ in range(ch)]
      elif pat=='byte-sweep':planes=[bytes((i+lane*137)%256 for i in range(n)) for lane in range(ch)]
      elif pat=='paired-deltas':
       if tag==3:planes=[bytes(c for i in range(128) for c in ((i+128*lane)%256,(i+128*(1-lane))%256)) for lane in range(ch)]
       else:planes=[bytes((i*17+lane*19)%256 for i in range(n)) for lane in range(ch)]
      elif pat=='saturation-recovery':
       seq=[127]*511+[255]*520+[0]*9+[255]*511+[127]*520
       planes=[bytes((seq[i%len(seq)]+128*lane)%256 for i in range(n)) for lane in range(ch)]
      elif pat=='scale-cooldown':
       seq=[127]*50+[0]*88+[255]*50+[128]*88
       for magnitude in range(128):seq += [127]*8+[magnitude]*8+[0]*8
       planes=[bytes((seq[i%len(seq)]+lane*128)%256 for i in range(n)) for lane in range(ch)]
      wire=bytes(v for s in zip(*planes) for v in s)
      f.write_bytes(sol(wire,rate,ch,tag,pat=='legacy-header'))
      j=json.loads(run([fp,'-v','error','-show_packets','-show_streams','-show_data','-of','json',f]))
      info=j['streams'][0];packets=len(j['packets'])
      need(info['codec_name']=='sol_dpcm' and int(info['codec_tag'],16)==tag and int(info['sample_rate'])==rate and info['channels']==ch and b''.join(hexdump(pkt['data']) for pkt in j['packets'])==wire,'SOL codec/tag/packet identity mismatch')
      fmt='s16le' if tag==3 else 'u8'
      ref=run([ff,'-v','error','-i',f,'-map','0:a:0','-c:a','pcm_'+fmt,'-f',fmt,'pipe:1'])
      need(len(ref)==len(wire)*2,'reference PCM extent')
      align=ch if tag==3 else 1
      for division in (4096,257*align,align if n<=256 else 17*align):
       dec=run([fm,'sol-decode61',rate,ch,tag,-3,division],wire)
       need(dec==ref,f'native decode mismatch {rate=} {tag=} {pat=} {ch=} {division=}')
      cases.append(dict(rate=rate,channels=ch,tag=tag,pattern=pat,reference_packets=packets,native_partitions=3,pcm_bytes=len(ref),wire_sha=sha(wire),pcm_sha=sha(ref)))
   bad=[('partial-wide-stereo',rate,2,3,0,4096,bytes(3)),('bad-wide-packet-division',rate,2,3,0,4095,bytes(4)),('wrong-channels',rate,3,1,0,4095,bytes(6)),('wrong-tag',rate,1,0,0,4096,bytes(6)),('unknown-tag',rate,1,4,0,4096,bytes(6)),('unsupported-rate',rate+1,1,1,0,4096,bytes(1)),('clock-overflow',rate,1,2,2**63-1,4096,bytes(1)),('packet-zero',rate,1,3,0,0,bytes(1)),('packet-oversized',rate,1,1,0,4097,bytes(1)),('fixture-oversized',rate,1,2,0,4096,bytes(65537)),('empty',rate,1,2,0,4096,b'')]
   for label,*v,data in bad:
    q=subprocess.run([fm,'sol-decode61',*map(str,v)],input=data,capture_output=True,timeout=60)
    need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([rate,label])
 print(json.dumps(dict(profile='SOL tags 1/2 U8 and 3 S16LE, 22050/44100 mono/stereo, packet decode only; SOL demux used only by external oracle',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
