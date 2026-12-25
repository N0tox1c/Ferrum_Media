#!/usr/bin/env python3
"""RoQ audio encoder fixed whole 735-frame units, FFmpeg9.1 exact chunk comparison."""
import argparse,random,tempfile,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump
def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 with tempfile.TemporaryDirectory() as td:
  f=Path(td)/'authored.roq'
  for ch in (1,2):
   for blocks in (1,2,7,8,9,10,17,64):
    n=blocks*735; r=random.Random(13790+blocks+ch)
    for pat in ('zero','noise','ramp','edges','impulse'):
     if pat=='noise':pcm=r.randbytes(n*ch*2)
     elif pat=='ramp':pcm=b''.join(struct.pack('<h',((i*137+(i%ch)*12345)&65535)-32768) for i in range(n*ch))
     elif pat=='edges':pcm=b''.join(struct.pack('<h',(-32768,32767,0,-1,1,-32767,32766,-16000)[(i//(ch*11)+i%ch)%8]) for i in range(n*ch))
     elif pat=='impulse':pcm=b''.join(struct.pack('<h',32767-i%ch*65535 if i//ch%31==0 else 0) for i in range(n*ch))
     else:pcm=bytes(n*ch*2)
     ref=run([ff,'-v','error','-f','s16le','-ar',22050,'-ac',ch,'-i','pipe:0','-c:a','roq_dpcm','-f','roq','pipe:1'],pcm)
     magic=struct.pack('<HIH',0x1084,0xffffffff,30)
     need(ref.startswith(magic),'reference magic')
     native=run([fm,'roq-dpcm-encode53',22050,ch,-7],pcm)
     need(ref[8:]==native,f'coded mismatch {ch=} {blocks=} {pat=}')
     f.write_bytes(magic+native)
     j=json.loads(run([fp,'-v','error','-f','roq','-show_packets','-show_streams','-show_data','-of','json',f]))
     info=j['streams'][0];packets=[hexdump(pkt['data']) for pkt in j['packets']]
     need(info['codec_name']=='roq_dpcm' and int(info['sample_rate'])==22050 and info['channels']==ch and b''.join(packets)==native,'packet identity mismatch')
     need(len(packets)==max(1,blocks-7),'reference chunk count mismatch')
     out=run([ff,'-v','error','-f','roq','-i',f,'-map','0:a:0','-c:a','pcm_s16le','-f','s16le','pipe:1'])
     need(len(out)==len(pcm),'PCM decode extent')
     if all(len(x)<=4104 for x in packets):
      local=run([fm,'roq-dpcm-decode52',22050,ch,-7],native);need(local==out,'native decode mismatch')
     cases.append(dict(channels=ch,blocks=blocks,pattern=pat,packets=len(packets),scalar_samples=n*ch,wire_sha=sha(native),pcm_sha=sha(out)))
   good=bytes(735*ch*2)
   bad=[('bad-rate',22051,ch,0,good),('bad-channels',22050,3,0,good),('overflow',22050,ch,2**63-1,good),('partial',22050,ch,0,good[:-2]),('empty',22050,ch,0,b''),('trailing',22050,ch,0,good+b'x'),('oversized',22050,ch,0,good*65)]
   for label,rate,channels,pts,data in bad:
    q=subprocess.run([fm,'roq-dpcm-encode53',str(rate),str(channels),str(pts)],input=data,capture_output=True,timeout=60)
    need(q.returncode!=0 and not q.stdout,'expected rejection '+label);rejected.append([ch,label])
 print(json.dumps(dict(profile='RoQ DPCM encoder 22050 Hz mono/stereo, first 1..8 whole blocks of 735 sample frames; continuation 735 after full eight-block first chunk; no padding/mux',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
