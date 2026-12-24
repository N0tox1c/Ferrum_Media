#!/usr/bin/env python3
"""ADX type3 500Hz elementary ADPCM independent FFmpeg 9.1 decode/encode cross-read."""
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
  f=Path(td)/'native.adx'
  for rate in (8000,16000,22050,32000,44100,48000):
   for ch in (1,2):
    for pat in ('smooth','noise','edges'):
     n=896;r=random.Random(13790+rate+ch)
     vals=[round(16000*math.sin(0.055*i+lane*0.5)) if pat=='smooth' else r.randint(-32768,32767) if pat=='noise' else [-32768,32767,0,-1,1][(i+lane)%5] for i in range(n) for lane in range(ch)]
     raw=struct.pack('<'+'h'*len(vals),*vals)
     run([ff,'-v','error','-y','-f','s16le','-ar',rate,'-ac',ch,'-i','pipe:','-c:a','adpcm_adx','-f','adx',f],raw)
     info=json.loads(run([fp,'-v','error','-show_streams','-of','json',f]))['streams'][0]
     need(info['codec_name']=='adpcm_adx' and int(info['sample_rate'])==rate and info['channels']==ch,'reference stream mismatch')
     blob=f.read_bytes();off=int.from_bytes(blob[2:4],'big')+4
     need(blob[:2]==b'\x80\x00' and blob[4:8]==bytes([3,18,4,ch]) and int.from_bytes(blob[8:12],'big')==rate and int.from_bytes(blob[16:18],'big')==500 and blob[18:20]==bytes([3,0]),'unexpected ADX header')
     size=n//32*18*ch
     code=blob[off:off+size];need(len(code)==size,'reference block extent')
     ref=run([ff,'-v','error','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'])
     need(len(ref)==len(raw),'reference PCM extent')
     dec=run([fm,'decode','adpcm_adx',rate,ch,-3],code);need(dec==ref,f'native decode mismatch {rate=} {ch=} {pat=}')
     enc=run([fm,'encode','adpcm_adx',rate,ch,-3],raw);need(len(enc)==size,'encoded extent')
     f.write_bytes(blob[:off]+enc+blob[off+size:])
     cross=run([ff,'-v','error','-i',f,'-c:a','pcm_s16le','-f','s16le','pipe:1'])
     native=run([fm,'decode','adpcm_adx',rate,ch,-3],enc)
     need(cross==native and len(cross)==len(raw),f'cross-read mismatch {rate=} {ch=} {pat=}')
     err=[abs(x-y) for x,y in zip(vals,struct.unpack('<'+'h'*len(vals),native))]
     rms=math.sqrt(sum(x*x for x in err)/len(err))
     need(rms< (150 if pat=='smooth' else 4000),'native reconstruction RMS')
     cases.append(dict(rate=rate,channels=ch,pattern=pat,frames=n,blocks=ch*n//32,reference_sha=sha(code),decoded_sha=sha(dec),native_sha=sha(enc),max_error=max(err),rms=rms))
   bad=[('truncated',['decode','adpcm_adx',rate,1,0],bytes(17)),('eof',['decode','adpcm_adx',rate,1,0],bytes([128])+bytes(17)),('partial_pcm',['encode','adpcm_adx',rate,1,0],bytes(62)),('wrong_channels',['decode','adpcm_adx',rate,3,0],bytes(54)),('unsupported_rate',['decode','adpcm_adx',rate+1,1,0],bytes(18)),('clock_overflow',['decode','adpcm_adx',rate,1,2**63-1],bytes(18))]
   for label,cmd,data in bad:
    r=subprocess.run([fm,*map(str,cmd)],input=data,capture_output=True,timeout=60)
    need(r.returncode!=0 and not r.stdout,'expected rejection '+label);rejected.append([rate,label])
 print(json.dumps(dict(profile='ADX type3 500Hz elementary decode/encode no container',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
