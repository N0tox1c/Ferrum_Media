"""Wave27 plain timed text framing and progressive MPEG2 aspect differential."""
import argparse,hashlib,json,pathlib,subprocess,tempfile
a=argparse.ArgumentParser()
for k in ('ffmpeg','candidate','ffmpeg-sha','candidate-sha'):a.add_argument('--'+k,required=True)
a=a.parse_args();ff=str(pathlib.Path(a.ffmpeg).resolve());fm=str(pathlib.Path(a.candidate).resolve())
def sha(b):return hashlib.sha256(b).hexdigest()
def run(cmd,b=b''):return subprocess.run(cmd,input=b,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True,timeout=45).stdout
assert sha(pathlib.Path(ff).read_bytes())==a.ffmpeg_sha and sha(pathlib.Path(fm).read_bytes())==a.candidate_sha
ref=[ff,'-v','error','-y'];cases=[];rejected=[]
with tempfile.TemporaryDirectory() as td:
 srt=pathlib.Path(td)/'s.srt';mp4=pathlib.Path(td)/'s.mp4'
 for text in ['hello','Русский текст','日本語','A'*511,'áéîø','12345','a b c']:
  raw=text.encode();srt.write_bytes(b'1\n00:00:00,000 --> 00:00:01,000\n'+raw+b'\n')
  enc=run(ref+['-i',str(srt),'-map','0:s','-c','copy','-bsf:s','text2movsub','-f','data','pipe:1'])
  assert run([fm,'text-bsf','text2movsub'],raw)==enc
  run(ref+['-i',str(srt),'-c:s','mov_text',str(mp4)])
  dec=run(ref+['-i',str(mp4),'-map','0:s','-c','copy','-bsf:s','mov2textsub','-f','data','pipe:1'])
  assert run([fm,'text-bsf','mov2textsub'],enc)==dec==raw
  cases.extend([{'encode':sha(enc)},{'decode':sha(dec)}])
 for wh in ['32x32','64x48','96x80','128x96']:
  src=run(ref+['-f','lavfi','-i','testsrc2=s='+wh,'-frames:v','1','-c:v','mpeg2video','-threads','1','-f','mpeg2video','pipe:1'])
  for ar in ['4:3','16:9']:
   out=run(ref+['-f','mpegvideo','-i','pipe:0','-map','0:v','-c','copy','-bsf:v','mpeg2_metadata=display_aspect_ratio='+ar.replace(':','/'),'-f','mpeg2video','pipe:1'],src)
   assert run([fm,'mpeg2-aspect',ar],src)==out;cases.append({'shape':wh,'aspect':ar,'bytes':len(out),'sha':sha(out)})
 for cmd,b,why in [(['text-bsf','text2movsub'],b'\xff','utf8'),(['text-bsf','text2movsub'],b'a'*65536,'oversize'),(['text-bsf','mov2textsub'],b'\0\1AB','trailing_style'),(['text-bsf','mov2textsub'],b'\0\5A','truncated'),(['mpeg2-aspect','16:9'],src+src,'merged'),(['mpeg2-aspect','4:3'],src[:47],'no_slices')]:
  r=subprocess.run([fm]+cmd,input=b,capture_output=True,timeout=15);assert r.returncode and not r.stdout;rejected.append(why)
print(json.dumps(dict(passed=len(cases),cases=cases,rejected=rejected,reference=a.ffmpeg_sha,candidate=a.candidate_sha)))
