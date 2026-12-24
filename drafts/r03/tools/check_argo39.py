#!/usr/bin/env python3
"""Argonaut Games elementary ADPCM independent FFmpeg 9.1 decode/encode cross-read."""
from check_wave06 import run,sha,need
import argparse,random,math,struct,tempfile,json,subprocess
from pathlib import Path
def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 with tempfile.TemporaryDirectory() as td:
  f=Path(td)/'native.asf'
  for rate in (8000,16000,22050,32000,44100,48000):
   for ch in (1,2):
    for pat in ('smooth','noise','edges'):
     n=896;r=random.Random(13790+rate+ch)
     vals=[round(16000*math.sin(0.055*i+lane*0.5)) if pat=='smooth' else r.randint(-32768,32767) if pat=='noise' else [-32768,32767,0,-1,1][(i+lane)%5] for i in range(n) for lane in range(ch)]
     raw=struct.pack('<'+'h'*len(vals),*vals)
     run([ff,'-v','error','-y','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:','-c:a','adpcm_argo','-f','argo_asf',f],raw)
     info=json.loads(run([fp,'-v','error','-show_streams','-of','json',f]))['streams'][0]
     need(info['codec_name']=='adpcm_argo' and int(info['sample_rate'])==rate and info['channels']==ch,'reference stream mismatch')
     blob=f.read_bytes();off=44
     need(blob[:4]==b'ASF\0' and int.from_bytes(blob[12:16],'little')==24 and int.from_bytes(blob[24:28],'little')==n//32 and int.from_bytes(blob[28:32],'little')==32 and int.from_bytes(blob[36:38],'little')==rate,'unexpected synthetic ASF header')
     size=n//32*17*ch
     code=blob[off:off+size];need(len(code)==size,'reference block extent')
     ref=run([ff,'-v','error','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'])
     need(len(ref)==len(raw),'reference PCM extent')
     dec=run([fm,'decode','adpcm_argo',rate,ch,-3],code);need(dec==ref,f'native decode mismatch {rate=} {ch=} {pat=}')
     enc=run([fm,'encode','adpcm_argo',rate,ch,-3],raw);need(len(enc)==size,'encoded extent')
     f.write_bytes(blob[:off]+enc+blob[off+size:])
     cross=run([ff,'-v','error','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'])
     native=run([fm,'decode','adpcm_argo',rate,ch,-3],enc)
     need(cross==native and len(cross)==len(raw),f'cross-read mismatch {rate=} {ch=} {pat=}')
     err=[abs(x-y) for x,y in zip(vals,struct.unpack('<'+'h'*len(vals),native))]
     rms=math.sqrt(sum(x*x for x in err)/len(err))
     need(rms< (60 if pat=='smooth' else 2 if pat=='edges' else 2500),'native reconstruction RMS')
     cases.append(dict(rate=rate,channels=ch,pattern=pat,frames=n,blocks=ch*n//32,reference_sha=sha(code),decoded_sha=sha(dec),native_sha=sha(enc),max_error=max(err),rms=rms))
   # Independently authored canonical controls exercise every shift and both
   # reconstruction orders with arbitrary signed residuals, not just encoder choices.
   for ch in (1,2):
    n=1024
    run([ff,'-v','error','-y','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:','-c:a','adpcm_argo','-f','argo_asf',f],bytes(n*ch*2))
    blob=f.read_bytes();r=random.Random(rate+ch+331)
    wire=bytearray()
    for control in range(32):
     for lane in range(ch):
      c=(control+lane*11)%32;wire.extend(bytes([(c//2)<<4|((c&1)<<2)])+bytes(r.randrange(256) for _ in range(16)))
    f.write_bytes(blob[:44]+wire)
    expected=run([ff,'-v','error','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'])
    got=run([fm,'decode','adpcm_argo',rate,ch,-3],wire)
    need(got==expected and len(got)==n*ch*2,'canonical control comparison')
    cases.append(dict(rate=rate,channels=ch,pattern='all-controls',frames=n,blocks=ch*32,reference_sha=sha(wire),decoded_sha=sha(got)))
   bad=[('truncated',['decode','adpcm_argo',rate,1,0],bytes(16)),('reserved-control',['decode','adpcm_argo',rate,1,0],bytes([1])+bytes(16)),('partial_pcm',['encode','adpcm_argo',rate,1,0],bytes(62)),('wrong_channels',['decode','adpcm_argo',rate,3,0],bytes(51)),('unsupported_rate',['decode','adpcm_argo',rate+1,1,0],bytes(17)),('clock_overflow',['decode','adpcm_argo',rate,1,2**63-1],bytes(17))]
   for label,cmd,data in bad:
    r=subprocess.run([fm,*map(str,cmd)],input=data,capture_output=True,timeout=60)
    need(r.returncode!=0 and not r.stdout,'expected rejection '+label);rejected.append([rate,label])
 print(json.dumps(dict(profile='ARGO canonical elementary decode/encode no container',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
