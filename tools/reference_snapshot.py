#!/usr/bin/env python3
"""Qualification only. Inspect an explicitly selected trusted installed FFmpeg, never media."""
import argparse, hashlib, json, os, platform, re, subprocess, threading, time
from pathlib import Path
TARGET='9.1'
CATS=('encoders','decoders','muxers','demuxers','formats','codecs','filters','bsfs','protocols','devices','hwaccels')
TITLES={**{k:'Formats:' for k in ('muxers','demuxers','formats')},**{k:k.capitalize()+':' for k in ('encoders','decoders','codecs','filters','devices')},'bsfs':'Bitstream filters:','protocols':'Supported file protocols:','hwaccels':'Hardware acceleration methods:'}
HELP={'encoders':'encoder','decoders':'decoder','muxers':'muxer','demuxers':'demuxer','filters':'filter','bsfs':'bsf','protocols':'protocol'}
EXTRAS={'full-help':['-h','full'],'pix-fmts':['-pix_fmts'],'sample-fmts':['-sample_fmts'],'layouts':['-layouts'],'dispositions':['-dispositions']}
NAME=re.compile(r'[A-Za-z0-9_][A-Za-z0-9_.+-]*\Z')
# 9.1 fftools/opt_common.c: show_filters emits two flags T/S even
# though its legend has three positions. 7.x also emits a third C flag.
FILTER_LEGEND={'T.. = Timeline support','.S. = Slice threading','..C = Command support',
               'A = Audio input/output','V = Video input/output',
               'N = Dynamic number and/or type of input/output','| = Source or sink filter'}
PAD=r'(?:[AV]+|N|\|)'
FILTER_ROW=re.compile(r'([T.][S.](?:[C.])?)\s+([^\s,]+)\s+('+PAD+'->'+PAD+r'(?:\s+.*)?)')
def binary_hash(path):
    if not path.is_file() or path.stat().st_size>1024**3: raise ValueError('expected regular local file <= 1 GiB')
    h=hashlib.sha256(); size=0
    with path.open('rb') as f:
        while chunk:=f.read(1024**2):
            size+=len(chunk)
            if size>1024**3: raise ValueError('binary grew past 1 GiB')
            h.update(chunk)
    return h.hexdigest()
def parse(cat,data):
    lines=data.decode('utf-8','replace').splitlines(); title=TITLES[cat]
    # 9.1 show_hwaccels prints a heading, zero or more names, and a
    # final blank line. Only the exact empty emission is a known-empty list;
    # empty/truncated/mixed diagnostic output is not evidence of zero rows.
    if cat=='hwaccels' and data in (b'Hardware acceleration methods:\n\n',b'Hardware acceleration methods:\r\n\r\n'):
        return [],[]
    if title not in lines: return [],['missing heading: '+title]
    rows,gaps,sections=[],[],set(); section=None; filter_width=None
    for n,line in enumerate(lines[lines.index(title)+1:],lines.index(title)+2):
        s=line.strip()
        if not s or re.fullmatch(r'-+',s): continue
        if cat=='filters':
            if s in FILTER_LEGEND: continue
        elif re.match(r'^[A-Za-z.|]+\s+=\s+',s): continue
        if cat=='protocols' and s in ('Input:','Output:'):
            section=s[:-1].lower(); sections.add(section); continue
        flags,token,desc,direction='','','',[]
        if cat in ('bsfs','protocols','hwaccels'):
            token=s
            if section: direction=[section]
        elif cat=='filters':
            m=FILTER_ROW.fullmatch(s)
            if m:
                flags,token,desc=m.groups()
                if filter_width is None: filter_width=len(flags)
                if len(flags)!=filter_width: token=''
        elif cat in ('encoders','decoders','codecs'):
            m=re.fullmatch(r'([A-Z.]{3,8})\s+(\S+)(?:\s+(.*))?',s)
            if m:
                flags,token,desc=m.groups(); desc=desc or ''
                if cat in ('encoders','decoders'): direction=['encode' if cat=='encoders' else 'decode']
                if cat=='codecs': direction=(['decode'] if flags[0]=='D' else [])+(['encode'] if flags[1]=='E' else [])
        else:
            m=re.fullmatch(r'([DEd]+)\s+(\S+)(?:\s+(.*))?',s.replace('D d ','Dd ').replace('E d ','Ed '))
            if m:
                flags,token,desc=m.groups(); desc=desc or ''; direction=(['demux'] if 'D' in flags else [])+(['mux'] if 'E' in flags else [])
        names=token.split(',')
        if not all(NAME.fullmatch(k) for k in names) or (cat=='protocols' and not section): gaps.append({'line':n,'text':line});continue
        rows.append(dict(name=names[0],aliases=names[1:],flags=flags,direction=direction,description=desc,line=n))
    if cat=='protocols' and sections!={'input','output'}: gaps.append('missing direction heading')
    if not rows: gaps.append('no rows; requires review')
    return rows,gaps

def help_ok(kind, data, name, aliases=(), version=TARGET):
    """Require the response heading to identify the requested component."""
    prefixes = {'encoder':'Encoder ', 'decoder':'Decoder ', 'muxer':'Muxer ',
                'demuxer':'Demuxer ', 'filter':'Filter ', 'bsf':'Bit stream filter '}
    line = data.decode('utf-8','replace').splitlines()
    if not line:
        return False
    if kind == 'protocol':
        m = re.fullmatch(r'([^ ]+) AVOptions:', line[0])
    else:
        prefix = prefixes.get(kind)
        if prefix is None:
            return False
        m = re.match(re.escape(prefix)+r'([^ ]+)(?: |$)', line[0])
    if not m:
        return False
    # 9.1 libavformat/async.c binds protocol 'async' to async_context_class,
    # whose literal AVClass name is 'Async'. No general case-folding.
    if version=='9.1' and kind=='protocol' and name=='async' and m[1]=='Async': return True
    returned = set(m[1].split(','))
    allowed = {name, *aliases}
    return bool(returned) and returned <= allowed and bool(returned & allowed)

def capture(argv, seconds, limit):
    """Bounded split byte streams; non-interactive, no shell, restricted environment."""
    env={'LANG':'C','LC_ALL':'C','AV_LOG_FORCE_NOCOLOR':'1'}
    for k in ('SystemRoot','WINDIR'):
        if k in os.environ: env[k]=os.environ[k]
    try:
        p=subprocess.Popen(argv,stdin=subprocess.DEVNULL,stdout=subprocess.PIPE,stderr=subprocess.PIPE,env=env)
    except OSError as e:
        return 'spawn-error',None,b'',str(e).encode()[:limit]
    chunks=[bytearray(),bytearray()]; lock=threading.Lock(); overflow=threading.Event(); remaining=limit
    def read(pipe,i):
        nonlocal remaining
        with pipe:
            while data:=pipe.read(16384):
                with lock:
                    n=min(remaining,len(data)); chunks[i].extend(data[:n]); remaining-=n
                    if n<len(data):
                        overflow.set();p.kill();return
    threads=[threading.Thread(target=read,args=(pipe,i),daemon=True) for i,pipe in enumerate((p.stdout,p.stderr))]
    for t in threads:t.start()
    state='ok'
    try:p.wait(timeout=seconds)
    except subprocess.TimeoutExpired:
        state='timeout';p.kill();p.wait()
    for t in threads:t.join(timeout=1)
    if any(t.is_alive() for t in threads):state='undrained-pipe'
    if overflow.is_set():state='output-limit'
    if p.returncode and state=='ok':state='nonzero'
    return state,p.returncode,bytes(chunks[0]),bytes(chunks[1])

def main():
    parser=argparse.ArgumentParser(description=__doc__)
    for key in ('binary','profile','output'):parser.add_argument('--'+key,required=True)
    parser.add_argument('--expected-binary-sha256');parser.add_argument('--all-help',action='store_true');parser.add_argument('--allow-mismatch-smoke',action='store_true')
    bounds={'command_seconds':(1,120,10),'total_seconds':(1,3600,900),'command_bytes':(1024,8*1024**2,4*1024**2),'total_bytes':(1024,256*1024**2,64*1024**2),'help_limit':(0,10000,10000)}
    for k,(_,_,default) in bounds.items():parser.add_argument('--'+k.replace('_','-'),type=int,default=default)
    a=parser.parse_args()
    for k,(lo,hi,_) in bounds.items():
        if not lo<=getattr(a,k)<=hi:parser.error(f'{k} must be {lo}..{hi}')
    if not re.fullmatch(r'[A-Za-z0-9][A-Za-z0-9._-]{0,95}',a.profile):parser.error('invalid profile')
    if a.expected_binary_sha256 and not re.fullmatch('[a-f0-9]{64}',a.expected_binary_sha256):parser.error('invalid binary digest')
    if not Path(a.binary).is_absolute() or a.binary.startswith(('//',chr(92)*2)):parser.error('expected absolute local binary path')
    try:m=snapshot(a)
    except (ValueError,OSError) as e:parser.exit(2,f'snapshot: {e}\n')
    print(json.dumps({'complete':m['complete'],'classification':m['reference']['classification'],'commands':len(m['commands']),'issues':len(m['issues'])},sort_keys=True))
    return 0 if m['complete'] else 3

def snapshot(a):
    binary=Path(a.binary).resolve(strict=True); digest=binary_hash(binary); out=Path(a.output)
    out.mkdir(exist_ok=False); raw=out/'raw';raw.mkdir()
    r=dict(expected_version=TARGET,version_token=None,exact_version_label=False,binary_path=str(binary),binary_sha256=digest,expected_binary_sha256=a.expected_binary_sha256,digest_match=(digest==a.expected_binary_sha256 if a.expected_binary_sha256 else None),source_provenance_verified=False,classification='UNVERIFIED')
    h=dict(requested_all=a.all_help,selectors_discovered=0,attempted=0,recognized=0,untested=None)
    m=dict(schema_version=1,reference=r,profile={'label':a.profile,'label_is_assertion':True,'os':platform.system(),'machine':platform.machine()},commands=[],catalogs={},help=h,issues=[],limits={k:getattr(a,k) for k in ('command_seconds','total_seconds','command_bytes','total_bytes','help_limit')},complete=False,complete_scope='Only these CLI listings and help selectors for one installed build; no source provenance, runtime behavior, implementation, or FULL parity claim.')
    used=0;end=time.monotonic()+a.total_seconds
    def run(key,cli):
        nonlocal used
        left=a.total_bytes-used;sec=end-time.monotonic()
        if left<=0 or sec<=0:raise TimeoutError('global capture budget exhausted')
        argv=['-hide_banner','-nostdin']+cli;seq=len(m['commands'])
        status,rc,stdout,stderr=capture([str(binary)]+argv,min(sec,a.command_seconds),min(left,a.command_bytes))
        row=dict(key=key,argv=argv,status=status,returncode=rc)
        for stream,data in [('stdout',stdout),('stderr',stderr)]:
            p=raw/f'{seq:05d}.{stream}';p.write_bytes(data);row[stream]={'path':p.relative_to(out).as_posix(),'bytes':len(data),'sha256':hashlib.sha256(data).hexdigest()}
        used+=len(stdout)+len(stderr);m['commands'].append(row)
        if status!='ok':m['issues'].append(f'{key}: {status}')
        return status,stdout+(b'\n' if stdout and stderr else b'')+stderr
    def collect():
        if r['digest_match'] is False:
            m['issues'].append('binary digest mismatch; did not execute');return
        status,data=run('version',['-version']);v=re.match(rb'ffmpeg version ([^\s]+)',data)
        if status!='ok' or not v:
            m['issues'].append('unusable FFmpeg version output');return
        r['version_token']=v[1].decode('utf-8','replace');r['exact_version_label']=r['version_token']==TARGET
        r['classification']='EXACT_LABEL_ONLY' if r['exact_version_label'] else 'MISMATCH'
        if not r['exact_version_label'] and not a.allow_mismatch_smoke:
            m['issues'].append('not exact target; stopping');return
        if not r['exact_version_label']:r['classification']='UNRELATED_SMOKE_FIXTURE'
        status,data=run('buildconf',['-buildconf'])
        if b'configuration:' not in data:m['issues'].append('unrecognised build configuration')
        selectors={}
        for cat in CATS:
            status,data=run(cat,['-'+cat]);rows,gaps=parse(cat,data);m['catalogs'][cat]={'rows':rows,'parse_gaps':gaps}
            if gaps:m['issues'].append(f'{cat}: {len(gaps)} parse gap(s)')
            if status=='ok' and cat in HELP:
                for row in rows:
                    selectors.setdefault((HELP[cat],row['name']),set()).update(row['aliases'])
            if status=='ok' and cat=='devices':
                for row in rows:
                    for direction in row['direction']:
                        selectors.setdefault((direction+'er',row['name']),set()).update(row['aliases'])
        for k,argv in EXTRAS.items():
            status,data=run(k,argv)
            markers={'full-help':b'usage: ffmpeg','pix-fmts':b'Pixel formats:','sample-fmts':b'depth','layouts':b'Individual channels:','dispositions':b'default'}
            if markers[k] not in data:m['issues'].append(f'{k}: unrecognised descriptor listing')
        h['selectors_discovered']=h['untested']=len(selectors)
        for kind,name in sorted(selectors)[:a.help_limit if a.all_help else 0]:
            key=kind+'='+name;status,data=run(key,['-h',key]);h['attempted']+=1;h['untested']-=1
            if status=='ok' and help_ok(kind,data,name,selectors[(kind,name)],r['version_token']):h['recognized']+=1
            else:m['issues'].append(f'{key}: descriptor help not confirmed')
    try:collect()
    except TimeoutError as e:m['issues'].append(str(e))
    r['binary_unchanged']=binary_hash(binary)==digest
    m['complete']=bool(r['exact_version_label'] and r['digest_match'] is True and r['binary_unchanged'] and not m['issues'] and len(m['catalogs'])==len(CATS) and a.all_help and h['recognized']==h['selectors_discovered'] and h['untested']==0)
    (out/'snapshot.json').write_text(json.dumps(m,ensure_ascii=False,indent=2,sort_keys=True)+'\n',encoding='utf-8');return m

if __name__=='__main__': raise SystemExit(main())
