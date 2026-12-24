from pathlib import Path
import subprocess as s, json, hashlib, sys, fractions
from fractions import Fraction
r=Path(__file__).resolve().parent
ff=r.parent/'ferrum-qualification-downloads/reference-rebuilt/ffmpeg';fp=ff.with_name('ffprobe')
candidate=r/'target/debug/rffmpeg'
pin={'ffmpeg':'fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651','ffprobe':'4449b09ba82a531f50534f712261f196a4afa20f6ccd3d73e34b642d93268154'}
def sha(b):return hashlib.sha256(b).hexdigest()
for p in (ff,fp):assert sha(p.read_bytes())==pin[p.name]
def run(a,check=True):
 x=s.run([str(x) for x in a],stdout=s.PIPE,stderr=s.PIPE,timeout=60)
 if check and x.returncode:raise RuntimeError(f'{a}: {x.stderr.decode(errors="replace")}')
 return x
def probe(p,ignore=False):
 return json.loads(run([fp,'-v','error',*(['-ignore_editlist','1'] if ignore else []),'-show_streams','-show_packets','-show_format','-of','json',p]).stdout)
def payloads(p,packets):
 b=p.read_bytes()
 return [(sha(b[int(x['pos']):int(x['pos'])+int(x['size'])]),int(x['dts']),int(x['pts'])-int(x['dts']),int(x['duration']),x['flags']) for x in packets]
def frames(p,start=None,dur=None):
 x=run([ff,'-v','error','-xerror','-i',p,*(['-ss',str(start/1000),'-t',str(dur/1000)] if start is not None else []),'-map','0:v:0','-an','-fps_mode','passthrough','-f','framemd5','-'])
 return [l.split(',')[-1].strip() for l in x.stdout.decode().splitlines() if l and not l.startswith('#')]
cases=[]; base=r/'fixtures';outdir=r/'outputs';outdir.mkdir(exist_ok=True)
for name,start,dur in [('video',0,1000),('video',2400,1200),('bframes-aac',2400,1200),('faststart-aac',800,1600),('noise-aac',2400,1200),('open-gop',2400,1200),('hevc-aac',2400,1200),('delayed-aac',0,1000),('delayed-aac',2400,1200),('twenty-second',3200,20000)]:
 p=base/(name+'.mp4');o=outdir/(f'{name}-{start}-{dur}.mp4')
 if o.exists():o.unlink()
 a=run([candidate,'clip','-i',p,'--start-ms',start,'--duration-ms',dur,'--allow-metadata-loss',o],False)
 row={'name':name,'start':start,'duration':dur,'rc':a.returncode,'stderr':a.stderr.decode(errors='replace'),'stdout':a.stdout.decode(errors='replace')}
 if a.returncode:
  row['output_exists']=o.exists();cases.append(row);continue
 report=json.loads(a.stdout);actual=Fraction(report['actual_start_ticks'],report['movie_timescale'])*1000;actdur=Fraction(report['actual_duration_ticks'],report['movie_timescale'])*1000;row['actual_start_ms']=str(actual);row['actual_duration_ms']=str(actdur);src=probe(p,True); dst=probe(o,True); vis=probe(o)
 # assert payloads contiguous in source sample order, exact CTS and sample duration
 tracks=[]
 for st in dst['streams']:
  idx=st['index'];ct=st['codec_type'];src_st=next(x for x in src['streams'] if x['codec_type']==ct);sa=payloads(p,[x for x in src['packets'] if x['stream_index']==src_st['index']]);da=payloads(o,[x for x in dst['packets'] if x['stream_index']==idx])
  matches=[]
  for i in range(len(sa)-len(da)+1):
   if [x[0] for x in sa[i:i+len(da)]]==[x[0] for x in da]:
    matches.append(i)
  assert matches and da,(name,ct,'payload')
  i=matches[0]; tb1=Fraction(src_st['time_base']);tb2=Fraction(st['time_base'])
  assert tb1==tb2,(name,ct,'timescale')
  assert all(sx[2:4]==dx[2:4] and sx[1]-sa[i][1]==dx[1]-da[0][1] for sx,dx in zip(sa[i:i+len(da)],da)),(name,ct,'timing')
  if ct=='video':assert 'K' in da[0][-1],(name,'first not sync')
  tracks.append(dict(kind=ct,codec=st['codec_name'],packet_count=len(da),source_first=i,source_first_dts=sa[i][1],output_first_dts=da[0][1],time_base=st['time_base'],visible_start=[v.get('start_time') for v in vis['streams'] if v['index']==idx],visible_duration=[v.get('duration') for v in vis['streams'] if v['index']==idx]))
 row['tracks']=tracks;row['format_duration']=vis['format']['duration']
 if any(x['codec_type']=='audio' for x in vis['streams']):
  st=next(x for x in vis['streams'] if x['codec_type']=='audio'); rate=int(st['sample_rate']); ch=int(st['channels']); block=ch*2
  raw=lambda q:run([ff,'-v','error','-xerror','-i',q,'-map','0:a:0','-vn','-f','s16le','-']).stdout
  try:
   a0=raw(p);a1=raw(o); src_audio=next(x for x in probe(p)["streams"] if x["codec_type"]=="audio");audio_base=Fraction(int(src_audio.get("start_pts",0)))*Fraction(src_audio["time_base"]);off=((actual/1000-audio_base)*rate).__floor__()*block; needed=actdur*rate//1000*block; ref=a0[off:off+needed];row['audio_frames']=len(a1)//block;row['audio_expected']=len(ref)//block;row['audio_full_exact']=a1==ref;row['audio_interior_exact']=a1[4096*block:-4096*block]==ref[4096*block:-4096*block] if len(a1)==len(ref) else False
  except Exception as e:row['audio_error']=str(e)
 try:
  f=frames(p,float(actual),float(actdur));g=frames(o);row['reference_frames']=len(f);row['native_visible_frames']=len(g);row['visible_frame_exact']=f==g
 except Exception as e:row['decode_error']=str(e)
 cases.append(row)
 # Check no-clobber of already generated output (even if bytes would match).
 h=sha(o.read_bytes()); b=run([candidate,'clip','-i',p,'--start-ms',start,'--duration-ms',dur,'--allow-metadata-loss',o],False);assert b.returncode and sha(o.read_bytes())==h
 print(json.dumps(row),flush=True)
print(json.dumps(cases,indent=2))
