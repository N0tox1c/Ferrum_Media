#!/usr/bin/env python3
"""Draft-only: reconcile one source registration report with one build snapshot."""
import argparse,hashlib,json,re,sys
from pathlib import Path
from collections import Counter,defaultdict
CATS=set('encoders decoders codecs muxers demuxers formats devices protocols bsfs filters hwaccels'.split())
OPS=set('codec.decode codec.encode parser.parse bsf.transform format.mux format.demux protocol.register filter.register device.capture device.output hw.codec_acceleration hw.device_context'.split())
def need(ok,msg):
    if not ok: raise ValueError(msg)
def token(x):
    need(isinstance(x,str) and re.fullmatch(r'[A-Za-z0-9_][A-Za-z0-9_.+-]*',x),'bad identifier');return x
def pin(v,p): return isinstance(p,str) and bool(re.fullmatch('[a-f0-9]{64}',p)) and v==p
def route(cat,d,flags):
    direct={('encoders','encode'):'codec.encode',('decoders','decode'):'codec.decode',('bsfs','listed'):'bsf.transform',('filters','listed'):'filter.register',('hwaccels','listed'):'hw.device_context',('protocols','input'):'protocol.register',('protocols','output'):'protocol.register'}
    if (cat,d) in direct: return direct[cat,d]
    if cat=='devices' or (cat in ('demuxers','muxers') and 'd' in flags): return {'demux':'device.capture','mux':'device.output'}.get(d)
    if (cat,d) in [('muxers','mux'),('demuxers','demux')]: return 'format.'+d

def reconcile(src,rt,pins,overrides=None,diagnostic=False):
    need(type(src['schema_version']) is int and type(rt['schema_version']) is int and src['schema_version']==rt['schema_version']==1 and src['kind']=='static-registration-observations' and src['complete'] is False,'unsupported input schema')
    p=token(rt['profile']['label']);ref=rt['reference'];cov=src['coverage'];cats=rt['catalogs'];sissues=src['issues'];rissues=rt['issues']
    fail=[];gaps=[]
    def ck(ok,msg):
        if not ok: fail.append(msg)
    ck(src.get('source_version')=='9.1','source-version');ck(pin(src.get('source_sha256'),pins.get('source')) and src.get('observed_archive_sha256')==src.get('source_sha256'),'source-digest');ck(src.get('scan_status')=='scanned' and not sissues,'source-scan')
    ck(set(cov)==OPS and all(c.get('status')=='scanned' for c in cov.values()),'source-coverage');ck(ref.get('version_token')==ref.get('expected_version')=='9.1' and ref.get('exact_version_label') is True and ref.get('classification')=='EXACT_LABEL_ONLY','runtime-version');ck(pin(ref.get('binary_sha256'),pins.get('binary')) and ref.get('binary_sha256')==ref.get('expected_binary_sha256') and ref.get('digest_match') is True and ref.get('binary_unchanged') is True,'runtime-digest');ck(rt.get('complete') is True and not rissues and set(cats)==CATS and all(c.get('rows') and c.get('parse_gaps')==[] for c in cats.values()),'runtime-coverage')
    sources={};runtime={};names=defaultdict(set);hits=set()
    for r in src['items']:
        op=token(r['family'])+'.'+token(r['operation']); sid='s:'+op+':'+token(r['symbol']);need(sid not in sources and isinstance(r['source'],str),'duplicate/invalid source item'); sources[sid]=r; names[op,token(r['name'])].add(sid)
        if op not in OPS: gaps.append({'unknown-source-operation':sid})
    counts=Counter(s.split(':')[1] for s in sources)
    for op in sorted(OPS): ck(counts[op]>0 and counts[op]==cov.get(op,{}).get('observed'),'source-row-count:'+op)
    need(not fail or diagnostic,'untrusted/incomplete observations: '+', '.join(fail))
    collisions=defaultdict(set)
    for cat,c in sorted(cats.items()):
        token(cat)
        if cat not in CATS: gaps.append({'unknown-catalog':cat})
        for g in c['parse_gaps']: gaps.append({'catalog':cat,'parse_gap':g})
        for row in c['rows']:
            name=token(row['name']); aliases=[token(a) for a in row['aliases']]
            for d in row['direction'] or ['listed']:
                rid='r:'+p+':'+cat+':'+token(d)+':'+name;need(rid not in runtime,'duplicate runtime id');op=route(cat,d,row['flags']);runtime[rid]=dict(catalog=cat,direction=d,operation=op,name=name,aliases=aliases,observation=row)
                if op is None and cat not in ('formats','codecs'): gaps.append({'unknown-catalog-or-direction':rid})
                for n in (name,*aliases): collisions[cat,d,n].add(rid)
    overrides={} if overrides is None else overrides; need(isinstance(overrides,dict) and not overrides.keys()-runtime.keys(),'unknown override ID')
    for rid,r in sorted(runtime.items()):
        op=r['operation'];name=r['name']; aa=r['aliases'];cat=r['catalog'];d=r['direction']; exact=names[op,name];hints=set().union(*(names[op,a] for a in aa)); coll=any(len(collisions[cat,d,n])>1 for n in (name,*aa));sid=None
        if rid in overrides:
            o=overrides[rid];sid=o['source_id'];reason=o['reason'];need(isinstance(reason,str) and reason.strip() and sid in sources and sid.split(':')[1]==op,'cross-operation/invalid override');r['reason']=reason;state='explicit-override'
        elif op is None: state='summary-only' if cat in ('formats','codecs') else 'unrecognized'
        elif len(exact)==1 and not (hints-exact) and not coll: state='exact';sid=next(iter(exact))
        elif exact or hints or coll: state='alias-needs-override' if not exact and len(hints)==1 and not coll else 'ambiguous'
        else: state='unmatched'
        r.update(state=state,source_id=sid,candidate_ids=sorted(exact|hints))
        if sid: hits.add(sid)
    return dict(schema_version=1,kind='draft-registration-reconciliation',complete=False,inventory_locked=False,classification='DIAGNOSTIC_ONLY' if diagnostic else 'DRAFT',limits='No build-to-source attestation, behavioral parity, applicability, required rows or denominator.',profile=p,source_version=src.get('source_version'),source_sha256=src.get('source_sha256'),binary_sha256=ref.get('binary_sha256'),runtime_version=ref.get('version_token'),trust_gaps=sorted(fail),source_issues=sissues,runtime_issues=rissues,gaps=gaps,source_coverage=cov,source_observations=sources,runtime_observations=runtime,unmatched_source_ids=sorted(sources.keys()-hits),counts=dict(source=len(sources),runtime=len(runtime),unmatched_source=len(sources)-len(hits),runtime_by_state=dict(Counter(r['state'] for r in runtime.values())),gaps=len(gaps),source_issues=len(sissues),runtime_issues=len(rissues),trust_gaps=len(fail)))

def read(path):
    def unique(pairs):
        d={}
        for k,v in pairs: need(k not in d,'duplicate JSON key');d[k]=v
        return d
    with path.open('rb') as f: data=f.read(32*1024*1024+1)
    need(len(data)<=32*1024*1024,'oversized input');return json.loads(data,object_pairs_hook=unique,parse_constant=lambda k:need(False,'invalid JSON constant')),hashlib.sha256(data).hexdigest()

def main(argv=None):
    ap=argparse.ArgumentParser(description=__doc__)
    for k in ('source','runtime','overrides'): ap.add_argument('--'+k,type=Path,required=k!='overrides')
    for k in ('source','binary','source-report','runtime-report'):ap.add_argument('--expected-'+k+'-sha256')
    ap.add_argument('--diagnostic',action='store_true'); a=ap.parse_args(argv)
    try:
        s,sh=read(a.source);r,rh=read(a.runtime);o,oh=read(a.overrides) if a.overrides else ({},None)
        for actual,exp in ((sh,a.expected_source_report_sha256),(rh,a.expected_runtime_report_sha256)):
            if exp is not None or not a.diagnostic: need(pin(actual,exp),'missing or mismatched trusted report digest')
        out=reconcile(s,r,{'source':a.expected_source_sha256,'binary':a.expected_binary_sha256},o,a.diagnostic)
        out['input_sha256']={'source_report':sh,'runtime_report':rh,'overrides':oh};print(json.dumps(out,indent=2,sort_keys=True,ensure_ascii=False));return 0
    except (ValueError,TypeError,KeyError,AttributeError,OSError) as exc: print('reconcile_catalog: '+str(exc),file=sys.stderr);return 2
if __name__=='__main__': sys.exit(main())
