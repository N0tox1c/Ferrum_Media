#!/usr/bin/env python3
"""Offline R00 qualification only. Benchmark one owned stereo WAV, never user media."""
import argparse
import hashlib
import io
import json
import math
import os
import platform
import re
import statistics
import struct
import subprocess
import threading
import time
import wave
from pathlib import Path
if __package__:
    from .reference_snapshot import binary_hash, capture, TARGET
else:
    from reference_snapshot import binary_hash, capture, TARGET
RATE=48000
FRAMES=48000
REPEATS=10
INPUT_SHA='62118c276b6cad3f8d192b47ea3dbf837031708e288d5a17885acc29f6625bbd'
U8_SHA='d315bf2173f376744ff01ddfe2a58f544df15f167767061c5e538f2aa98d89b3'
def digest(data): return hashlib.sha256(data).hexdigest()

def fixture():
    """Independent Python oracle for fm-make-fixture 48000 2 48000."""
    pcm=bytearray(); expected=bytearray()
    for i in range(FRAMES):
        for u in ((257*i+1)&65535,(911*i+1000)&65535):
            pcm.extend(struct.pack('<H',u)); expected.append((u>>8)^128)
    f=io.BytesIO()
    with wave.open(f,'wb') as w:
        w.setparams((2,2,RATE,0,'NONE',''));w.writeframes(pcm)
    source=f.getvalue()
    if digest(source)!=INPUT_SHA or digest(expected)!=U8_SHA: raise ValueError('fixture oracle digest mismatch')
    return source,bytes(expected)

def verify_output(path,expected):
    if not path.is_file() or path.stat().st_size>1048576: raise ValueError('missing or oversized result')
    data=path.read_bytes()
    with wave.open(io.BytesIO(data),'rb') as w:
        observed=(w.getnchannels(),w.getsampwidth(),w.getframerate(),w.getnframes(),w.getcomptype())
        if observed!=(2,1,RATE,FRAMES,'NONE'):raise ValueError(f'format/count mismatch: {observed}')
        pcm=w.readframes(FRAMES+1)
    if pcm!=expected:raise ValueError('PCM payload differs from independent oracle')
    return dict(file_sha256=digest(data),pcm_sha256=digest(pcm),bytes=len(data),frames=FRAMES,channels=2,rate=RATE,bits=8)

def local(path):
    p=Path(path)
    if not p.is_absolute() or str(path).startswith(('//',chr(92)*2)):raise ValueError('expected absolute local executable path')
    return p.resolve(strict=True)

def convert(argv):
    # A watchdog avoids timed Popen.wait polling bias for this short fixture.
    env={'LANG':'C','LC_ALL':'C','AV_LOG_FORCE_NOCOLOR':'1'}
    env.update({k:os.environ[k] for k in ('SystemRoot','WINDIR') if k in os.environ})
    expired=threading.Event()
    start=time.perf_counter_ns()
    with subprocess.Popen([str(x) for x in argv],stdin=subprocess.DEVNULL,stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,env=env) as proc:
        def expire():
            if proc.poll() is None:
                expired.set()
                try: proc.kill()
                except ProcessLookupError: pass
        guard=threading.Timer(5,expire);guard.daemon=True;guard.start()
        try:
            rc=proc.wait();elapsed=time.perf_counter_ns()-start
        finally:
            guard.cancel();guard.join()
    if expired.is_set() or rc:
        raise ValueError(f'conversion failed rc={rc}, timeout={expired.is_set()}')
    return elapsed

def run(a):
    exe=local(a.binary);out=Path(a.output).resolve();out.mkdir(mode=0o700,exist_ok=False)
    actual=binary_hash(exe)
    r=dict(schema_version=1,scope='One host, one owned WAV and CLI process including startup/file I/O. Not FFmpeg parity, release acceptance, or runtime dependency.',classification='NOT_RUN',observed_target_measurement=False,verified_target_measurement=False,result='NOT_RUN',reference={'target_version':TARGET,'binary':str(exe),'binary_sha256':actual,'expected_binary_sha256':a.expected_binary_sha256,'source_build_provenance_verified':False},host={'system':platform.platform(),'machine':platform.machine(),'processor':platform.processor() or None,'python':platform.python_version()},clock='perf_counter_ns; child spawn to blocking reap with watchdog; OS cache uncontrolled; not pure DSP',runs=[],errors=[])
    def checked(argv,limit=131072):
        start=time.perf_counter_ns();state,rc,o,e=capture([str(x) for x in argv],5,limit);dt=time.perf_counter_ns()-start
        if state!='ok' or rc!=0:raise ValueError(f'{Path(str(argv[0])).name} {state}, rc={rc}: '+e[:512].decode('utf-8','replace'))
        return dt,o,e
    try:
        if actual!=a.expected_binary_sha256:raise ValueError('binary digest mismatch; did not execute')
        _,o,e=checked([exe,'-hide_banner','-nostdin','-version']);version=o+e
        (out/'version.txt').write_bytes(version);match=re.match(rb'ffmpeg version ([^\s]+)',version)
        if not match:raise ValueError('unrecognised FFmpeg version output')
        token=match[1].decode('ascii','replace');r['reference']['version_token']=token
        if token!=TARGET and not a.allow_mismatch_smoke:raise ValueError('not exact 9.1; no conversion executed')
        r['classification']='EXACT_VERSION_AND_BINARY_DIGEST' if token==TARGET else 'UNRELATED_SMOKE_FIXTURE'
        _,o,e=checked([exe,'-hide_banner','-nostdin','-buildconf']);cfg=o+e
        (out/'buildconf.txt').write_bytes(cfg)
        if b'configuration:' not in cfg:raise ValueError('unrecognised build configuration')
        r['reference'].update(version_sha256=digest(version),buildconf_sha256=digest(cfg))
        source,expected=fixture(); generator='python-stdlib-independent-fallback'
        if a.fixture_tool:
            tool=local(a.fixture_tool); toolsha=binary_hash(tool)
            if toolsha!=a.fixture_tool_sha256:raise ValueError('fixture generator digest mismatch; did not execute')
            _,generated,_=checked([tool,str(RATE),'2',str(FRAMES)],262144)
            if binary_hash(tool)!=toolsha or generated!=source:raise ValueError('fixture generator changed or disagrees with independent oracle')
            source=generated;generator='fm-make-fixture';r['fixture_tool']={'path':str(tool),'sha256':toolsha}
        p=out/'source.wav';p.write_bytes(source)
        r['fixture']=dict(generator=generator,input_sha256=INPUT_SHA,expected_pcm_sha256=U8_SHA,sample_frames=FRAMES,samples=2*FRAMES,rate=RATE,operation='stereo signed PCM16-le WAV to stereo unsigned PCM8 WAV; no resampling')
        opts=['-hide_banner','-nostdin','-v','error','-n','-fflags','+bitexact','-threads','1','-protocol_whitelist','file','-f','wav','-i',str(p),'-map','0:a:0','-filter_threads','1','-ac','2','-ar',str(RATE),'-c:a','pcm_u8','-threads','1','-flags:a','+bitexact','-map_metadata','-1','-fflags','+bitexact','-fs','1048576','-f','wav']
        r['argv_template']=[str(exe),*opts,'<new-output.wav>'];r['protocol']={'prime_runs':1,'measured_runs':REPEATS,'per_process_seconds':5,'filesize_cap':1048576,'audio_threads':1,'filter_threads':1,'warmup_note':'First invocation is reported separately, not a cold-cache guarantee; each run starts a new process.'}
        for i in range(REPEATS+1):
            dst=out/f'run-{i:02}.wav';dt=convert([exe,*opts,str(dst)])
            meta=verify_output(dst,expected)
            r['runs'].append(dict(index=i,phase='first' if i==0 else 'measured',wall_ns=dt,path=dst.name,**meta))
        if binary_hash(exe)!=actual:raise ValueError('binary changed during benchmark')
        ns=sorted(x['wall_ns'] for x in r['runs'][1:]);median=statistics.median(ns)
        r['summary']={'first_ns':r['runs'][0]['wall_ns'],'median_ns':median,'p95_nearest_rank_ns':ns[math.ceil(.95*len(ns))-1],'min_ns':ns[0],'max_ns':ns[-1],'audio_seconds_per_wall_second_at_median':(FRAMES/RATE)*1e9/median}
        r['result']='PASS';r['observed_target_measurement']=bool(token==TARGET)
    except (ValueError,OSError,EOFError,wave.Error) as e:
        r['errors'].append(str(e));r['result']='FAIL' if r['classification']!='NOT_RUN' else 'NOT_RUN'
    (out/'benchmark.json').write_text(json.dumps(r,sort_keys=True,indent=2)+'\n',encoding='utf-8');return r

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for key in ('binary','output','expected-binary-sha256'):p.add_argument('--'+key,required=True)
    p.add_argument('--fixture-tool');p.add_argument('--fixture-tool-sha256');p.add_argument('--allow-mismatch-smoke',action='store_true');a=p.parse_args()
    if bool(a.fixture_tool)!=bool(a.fixture_tool_sha256):p.error('supply both fixture tool and expected generator digest')
    if any(not re.fullmatch('[a-f0-9]{64}',v) for v in (a.expected_binary_sha256,a.fixture_tool_sha256) if v is not None):p.error('expected lowercase 64-digit SHA-256')
    try:r=run(a)
    except (ValueError,OSError) as e:p.exit(2,f'bench: {e}\n')
    print(json.dumps({k:r[k] for k in ('classification','result','observed_target_measurement','verified_target_measurement')},sort_keys=True))
    return 0 if r['observed_target_measurement'] else 3

if __name__=='__main__':raise SystemExit(main())
