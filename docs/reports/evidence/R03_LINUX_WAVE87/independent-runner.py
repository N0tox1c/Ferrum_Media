from pathlib import Path
import hashlib, subprocess as s, os, sys, json
from concurrent.futures import ThreadPoolExecutor, as_completed
from tempfile import TemporaryDirectory
root=Path('/workspace/scratch/1d9c1485472d')
repo=root/'ferrum-wave87'; wd=repo/'drafts/r03'; E=root/'reviewer87/log'; E.mkdir(parents=True,exist_ok=True)
p=sys.argv[1]; tool=root/'ferrum-qualification-downloads/rust-1.85.1-local/bin'
target=root/'reviewer86/target'
env=dict(os.environ,PATH=str(tool)+':'+os.environ['PATH'], RUSTC=str(tool/'rustc'), RUSTDOC=str(tool/'rustdoc'), CARGO_HOME=str(root/'reviewer86/cargo'), CARGO_TARGET_DIR=str(target), CARGO_NET_OFFLINE='true')
def sha(path):return hashlib.sha256(Path(path).read_bytes()).hexdigest()
pins={
 'reference-tscc': ('8e4160cf7ccd5492037eb554a9df0b56b12cf0b207c5745c21774a9f3f1015b3','ab4ebec8e706545223dcd99e4e88d0dc434e564fd1165450c6aee80028641d26'),
 'reference-rebuilt': ('fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651','4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154'),
 'reference-png': ('5669c5ca7d6a3143a68f44ea261c2f0e5c19a1d2cb6d9484f28df5c5901b491a','8da96b2bfceb4b7790556f69f60a61f9ba4ec4e4c8be724c761857879fb2fe6a'),
 'reference-zmbv': ('8a15c2bd5299aa298228270c1cccc0dad6c64328844e41a82e9c9959035d7d6d','09a5e60766d63c961882b1dcd243fac2987076d4039a4b4671f15375b41edfab'),
 'reference-av1': ('6b3bba63212e6ae3632a617609e80ecb31cea45e617e2f94cf6a50d496f1a662','4da69380320160561dc58818162fade986acf1ba6b73a6d91a12e7be37bf4678')
}
def ref(name):
 d=root/'ferrum-qualification-downloads'/name
 f,fp=d/'ffmpeg',d/'ffprobe'
 assert (sha(f),sha(fp))==pins[name],name
 return f,fp
base=ref('reference-rebuilt'); png=ref('reference-png'); av1=ref('reference-av1'); zmbv=ref('reference-zmbv'); tscc=ref('reference-tscc')
gen=Path('/usr/bin/ffmpeg'); gpin='51ed6e2755d9e0a99607670e0783784be02bde417c933e7fc41ec5693b450983'; assert sha(gen)==gpin
a=['--locked','--offline','--jobs','3']+(['--release'] if p=='release' else [])
def run(name,cmd,ext='log',stderr=None):
 with TemporaryDirectory(prefix=f'fm87-independent-{p}-{name}-') as temp:
  return run_isolated(name,cmd,ext,stderr,dict(env,TMPDIR=temp))
def run_isolated(name,cmd,ext,stderr,job_env):
 with (E/f'independent-{name}.{ext}').open('wb') as out:
  if stderr:
   with (E/f'independent-{name}.stderr').open('wb') as err: r=s.run(cmd,cwd=wd,env=job_env,stdout=out,stderr=err)
  else:r=s.run(cmd,cwd=wd,env=job_env,stdout=out,stderr=s.STDOUT)
 (E/f'independent-{name}.exit').write_text(str(r.returncode)+'\n')
 print(p,name,r.returncode,flush=True)
 if r.returncode:raise SystemExit(r.returncode)
run('test',[str(tool/'cargo'),'test']+a)
run('build',[str(tool/'cargo'),'build','--bin','fm-codec-fixture']+a)
candidate=target/p/'fm-codec-fixture'; csha=sha(candidate)
(E/f'independent-candidate.sha256').write_text(csha+'  fm-codec-fixture\n')
(E/f'independent-catalog.tsv').write_bytes(s.check_output([str(candidate),'catalog'],cwd=wd,env=env))
for category in ('parser','bsf'):
 (E/f'independent-{category}-catalog.tsv').write_bytes(s.check_output([str(candidate),category+'-catalog'],cwd=wd,env=env))
jobs=[]
prior=repo/'docs/reports/evidence/R03_LINUX_WAVE86'
names=set(json.loads((prior/'independent-review.json').read_text())['counts'])
newnames={f.stem.removeprefix('check_') for f in (wd/'tools').glob('check*87.py')}
assert newnames, newnames
names|=newnames
def enqueue(name,args,ext,stderr):
 if name in names: jobs.append((name,args,ext,stderr))
for f in sorted((wd/'tools').glob('check*.py'))+[prior.parent/'R03_LINUX_WAVE66'/'independent-aac-wave07-only.py']:
 name=f.stem.removeprefix('check_')
 if f.name=='independent-aac-wave07-only.py': name='aac_wave07_only'
 if not any(n==name or n.startswith(name+'-') for n in names):continue
 help=s.check_output(['python3',str(f),'--help'],text=True,cwd=wd)
 ff,fp=tscc if name.startswith('tscc') else av1 if name.startswith('av1') and name!='av1_td25' else png if name=='png_index19' else zmbv if name.startswith('zmbv') else base
 args=['python3',str(f),'--candidate',str(candidate),'--candidate-sha',csha,'--ffmpeg',str(ff),'--ffmpeg-sha',sha(ff)]
 if '--ffprobe ' in help: args+=['--ffprobe',str(fp),'--ffprobe-sha',sha(fp)]
 if '--png-ffmpeg ' in help:args+=['--png-ffmpeg',str(png[0]),'--png-ffmpeg-sha',sha(png[0])]
 if '--fixture-generator ' in help:
  args+=['--fixture-generator',str(gen)]
  if '--fixture-generator-sha ' in help:args+=['--fixture-generator-sha',gpin]
 if '--producer ' in help:args+=['--producer',str(gen),'--producer-sha',gpin]
 if '--generator ' in help:args+=['--generator',str(gen),'--generator-sha',gpin]
 if name in ("gsm_encode33","gsm_decode34"):
  libgsm=Path("/usr/lib/x86_64-linux-gnu/libgsm.so.1.0.19"); assert sha(libgsm)=="48b02117a3edb6834a2063e1f17fb1e50ac8354e1a9c309b20303ef47294c2aa"; args+=["--reference-libgsm",str(libgsm)]
 if name=='vp9_temporal_profile36':
  for profile in ('4228','4448'):enqueue(name+'-'+profile,args+['--profile',profile],'json',True)
 elif name=='vp9_temporal_profile35':
  for profile in ('42210','42012','44412'):enqueue(name+'-'+profile,args+['--profile',profile],'json',True)
 elif name=='vp9_chroma18':
  for profile in ('422','444','44412','42210'):enqueue(name+'-'+profile,args+['--profile',profile],'json',True)
 elif name in ('av1_professional20','av1_professional_decode21'):
  for profile in ('42210','42012','44412'):enqueue(name+'-'+profile,args+['--profile',profile],'json',True)
 elif name=='av1_odd_chroma24':
  for profile in ('420','42010','444','42210','42012','44412'):enqueue(name+'-'+profile,args+['--profile',profile],'json',True)
 elif name=='av1_gray_high23':
  for depth in ('10','12'):enqueue(name+'-'+depth,args+['--depth',depth],'json',True)
 elif name=='av1_gray20':
  enqueue(name,args,'json',True)
  enqueue(name+'-odd',args+['--odd-sizes'],'json',True)
 elif '--codec ' in help:
  for codec in ('mpeg1video','mpeg2video'):enqueue(name+'-'+codec,args+['--codec',codec],'json',True)
 else:enqueue(name,args,'json',True)

assert {job[0] for job in jobs}==names, names-{job[0] for job in jobs}
assert len(jobs)==len(names)
with ThreadPoolExecutor(max_workers=3 if p=='debug' else 2) as pool:
 futures=[pool.submit(run,*job) for job in jobs]
 for future in as_completed(futures):future.result()
