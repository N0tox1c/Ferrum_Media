from pathlib import Path
import hashlib, subprocess as s, os, sys, json, struct,wave,tempfile
root=Path('/workspace/scratch/1d9c1485472d')
repo=root/'ferrum-wave23'; E=repo/'docs/reports/evidence/R03_LINUX_WAVE23'; E.mkdir(parents=True,exist_ok=True)
p=sys.argv[1]; tool=root/'ferrum-qualification-downloads/rust-1.85.1-local/bin'
target=root/f'core-wave23-{p}'
env=dict(os.environ,PATH=str(tool)+':'+os.environ['PATH'], RUSTC=str(tool/'rustc'),RUSTDOC=str(tool/'rustdoc'), CARGO_HOME=str(root/'cargo-core-wave23'),CARGO_TARGET_DIR=str(target),CARGO_NET_OFFLINE='true')
a=['--locked','--offline','--jobs','2']+(['--release'] if p=='release' else [])
def run(tag,args,cwd,ext='log'):
 with (E/f'{tag}-{p}.{ext}').open('wb') as out:
  r=s.run(list(map(str,args)),cwd=cwd,env=env,stdout=out,stderr=s.STDOUT if ext=='log' else None)
 (E/f'{tag}-{p}.exit').write_text(str(r.returncode)+'\n')
 print(tag,p,r.returncode,flush=True)
 if r.returncode:raise SystemExit(r.returncode)
def sha(b):return hashlib.sha256(b).hexdigest()
run('core',[tool/'cargo','test','--workspace']+a,repo)
run('r02',[tool/'cargo','test']+a,repo/'drafts/r02')
run('r02-cli-build',[tool/'cargo','build','--bins']+a,repo/'drafts/r02')
rf=target/p/'rffmpeg'; rp=target/p/'rffprobe'
run('r02-cli',['python3',repo/'drafts/r02/tools/check_vertical.py','--rffmpeg',rf,'--rffprobe',rp],repo/'drafts/r02','json')
ff=root/'ferrum-qualification-downloads/reference-rebuilt/ffmpeg'; fp=ff.parent/'ffprobe'
assert sha(ff.read_bytes())=='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
assert sha(fp.read_bytes())=='4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154'
def call(args,ok=True):
 z=s.run(list(map(str,args)),capture_output=True,timeout=60)
 assert (z.returncode==0)==ok,(args,z.stderr.decode(errors='replace')[:300])
 return z.stdout
def read(f):
 with wave.open(str(f),'rb') as w:return (w.getframerate(),w.getnchannels(),w.getnframes(),w.readframes(w.getnframes()))
cases=[]
with tempfile.TemporaryDirectory() as t:
 d=Path(t)
 for rate,ch,n in ((44100,1,73),(48000,2,211)):
  data=struct.pack('<%dh'%(n*ch),*[((i*917+231)%65536)-32768 for i in range(n*ch)])
  src=d/'src.wav';native=d/'native.wav';ref=d/'ref.wav';back=d/'back.wav';denied=d/'denied.wav';raw=d/'src.raw'
  for f in (src,native,ref,back,denied,raw):
   if f.exists():f.unlink()
  raw.write_bytes(data)
  with wave.open(str(src),'wb') as w:w.setparams((ch,2,rate,n,'NONE','not compressed'));w.writeframes(data)
  call([rf,'-i',src,native])
  got=call([ff,'-v','error','-i',native,'-c:a','pcm_s16le','-f','s16le','pipe:1'])
  assert got==data
  call([ff,'-v','error','-f','s16le','-ar',rate,'-ac',ch,'-i',raw,'-c:a','pcm_s16le','-metadata','title=Ferrum PCM identity fixture','-f','wav',ref])
  probe=json.loads(call([rp,ref]))
  call([rf,'-i',ref,denied],False);assert not denied.exists()
  call([rf,'-i',ref,'--allow-metadata-loss',back])
  assert read(back)==(rate,ch,n,data)
  oracle=json.loads(call([fp,'-v','error','-show_streams','-of','json',native]))
  assert int(oracle['streams'][0]['sample_rate'])==rate and oracle['streams'][0]['channels']==ch
  cases.append({'rate':rate,'channels':ch,'frames':n,'samples':n*ch,'pcm_sha256':sha(data),'native_sha256':sha(native.read_bytes()),'reference_sha256':sha(ref.read_bytes()),'roundtrip_sha256':sha(back.read_bytes()),'native_probe':probe,'metadata_loss_rejection':True})
(E/f'r02-cross-{p}.json').write_text(json.dumps({'scope':'PCM16 WAV identity cross-read, no release gate claim','result':'PASS','binaries':{f.name:sha(f.read_bytes()) for f in (rf,rp,ff,fp)},'cases':cases},indent=2)+'\n')
(E/f'r02-cross-{p}.exit').write_text('0\n')
print('r02-cross',p,'PASS',sum(x['samples'] for x in cases),flush=True)
