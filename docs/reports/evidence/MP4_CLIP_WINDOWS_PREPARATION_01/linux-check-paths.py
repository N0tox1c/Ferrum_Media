import hashlib,json,os,subprocess,tempfile
from pathlib import Path
root=Path(__file__).parent.resolve(); exe=root/'release/rffmpeg';ff='/usr/bin/ffmpeg'
def sha(p):return hashlib.sha256(p.read_bytes()).hexdigest()
def run(cmd):return subprocess.run([str(x) for x in cmd],capture_output=True,timeout=30)
with tempfile.TemporaryDirectory(prefix='win83-paths-') as td:
 p=Path(td)/'Папка с пробелами 日本語';p.mkdir();src=p/'исходник clip.mp4';dst=p/'-результат 録画.mp4';r=run([ff,'-v','error','-f','lavfi','-i','testsrc2=s=96x64:r=25:d=4','-f','lavfi','-i','anoisesrc=c=white:a=0.08:r=48000:d=4:seed=9','-c:v','libx264','-preset','ultrafast','-g','25','-keyint_min','25','-sc_threshold','0','-bf','0','-c:a','aac','-b:a','64k','-movflags','+faststart',src]);assert r.returncode==0,r.stderr
 before=sha(src);base=[exe,'clip','-i',src,'--start-ms','1200','--duration-ms','1000','--allow-metadata-loss','--'];r=run([*base,dst]);assert r.returncode==0 and dst.is_file() and sha(src)==before,(r.stdout,r.stderr);checks=[{'name':'unicode-space-leading-dash','report':json.loads(r.stdout),'output_sha256':sha(dst)}]
 hard=p/'input hardlink.mp4';os.link(src,hard);symlink=p/'output symlink.mp4';symlink.symlink_to(src.name);dangling=p/'dangling symlink.mp4';dangling.symlink_to('absent.mp4')
 for name,out in [('existing-destination',dst),('literal-same-path',src),('hardlink-alias',hard),('symlink-alias',symlink),('dangling-symlink',dangling)]:
  old=sha(out) if out.exists() else None;r=run([*base,out]);assert r.returncode!=0 and not r.stdout and sha(src)==before and (sha(out) if out.exists() else None)==old,(name,r.stdout,r.stderr);checks.append({'name':name,'exit':r.returncode,'stderr':r.stderr.decode(errors='replace')})
 assert not list(p.glob('.fm-r02-*.tmp'));print(json.dumps({'candidate':sha(exe),'source_sha256':before,'checks':checks,'no_stage_left':True},ensure_ascii=False,indent=2))
