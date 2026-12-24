#!/usr/bin/env python3
"""Native named libgsm-compatible GSM D profile; distinguish FFmpeg internal differences."""
import argparse,ctypes,json,random,struct,subprocess
from pathlib import Path
from check_wave03 import run,sha,need
from check_gsm_encode33 import material,libwire,LIBGSM_SHA

def decode(lib_path,wire):
    need(sha(lib_path.read_bytes())==LIBGSM_SHA,'libgsm pin mismatch')
    lib=ctypes.CDLL(str(lib_path.resolve()));lib.gsm_create.argtypes=[];lib.gsm_create.restype=ctypes.c_void_p
    lib.gsm_destroy.argtypes=[ctypes.c_void_p];lib.gsm_destroy.restype=None
    lib.gsm_decode.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_ubyte),ctypes.POINTER(ctypes.c_short)];lib.gsm_decode.restype=ctypes.c_int
    h=lib.gsm_create();need(h,'allocation failed')
    try:
        out=bytearray()
        for i in range(0,len(wire),33):
            src=(ctypes.c_ubyte*33).from_buffer_copy(wire[i:i+33]);dst=(ctypes.c_short*160)()
            need(lib.gsm_decode(h,src,dst)==0,'libgsm rejected input')
            out.extend(struct.pack('<160h',*dst))
        return bytes(out)
    finally:lib.gsm_destroy(h)

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+n,required=True,type=Path);p.add_argument('--'+n+'-sha',required=True)
    p.add_argument('--reference-libgsm',required=True,type=Path)
    a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
    for b,n in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
        need(sha(b.read_bytes())==getattr(a,n+'_sha'),'pin mismatch: '+n)
        if b!=fm:need(run([b,'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference')
    cases=[];rejected=[]
    for kind,n in [('silence',3),('impulses',29),('noise',31),('low',19),('edges',23),('random-fields',21)]:
        if kind=='random-fields':
            rng=random.Random(8554);wire=b''.join(bytes([0xd0|rng.randrange(16)])+rng.randbytes(32) for i in range(n))
        else:wire=libwire(a.reference_libgsm,material(kind,n))
        pcm=decode(a.reference_libgsm,wire)
        native=run([fm,'gsm-libgsm-decode',8000,1,-160],wire)
        need(native==pcm and len(pcm)==320*n,'libgsm exact mismatch '+kind)
        # FFmpeg internal decoder may reject invalid lags for randomized parameters; do not treat as parity.
        proc=subprocess.run(list(map(str,[ff,'-v','error','-f','gsm','-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:1'])),input=wire,capture_output=True,timeout=25)
        ffstats=dict(status='rejected_or_different_extent',exit=proc.returncode,bytes=len(proc.stdout))
        if proc.returncode==0 and len(proc.stdout)==len(pcm):
            diffs=[abs(x-y) for x,y in zip(struct.unpack('<%dh'%(160*n),pcm),struct.unpack('<%dh'%(160*n),proc.stdout))]
            ffstats=dict(status='exact' if pcm==proc.stdout else 'different',max_abs_error=max(diffs),different_samples=sum(bool(d) for d in diffs),pcm_sha=sha(proc.stdout))
        cases.append(dict(signal=kind,frames=n,wire_sha=sha(wire),libgsm_pcm_sha=sha(pcm),ffmpeg_internal=ffstats))
    need(any(x['ffmpeg_internal']['status']=='different' for x in cases),'internal discrepancy disappeared; investigate oracle')
    good=libwire(a.reference_libgsm,material('silence',1))
    for k,args,raw in [('rate',[16000,1,0],good),('stereo',[8000,2,0],good),('prefix',[8000,1,0],b'\0'+good[1:]),('truncation',[8000,1,0],good[:-1]),('late_invalid',[8000,1,0],good+b'\0'*33),('empty',[8000,1,0],b''),('pts_overflow',[8000,1,2**63-155],good)]:
        r=subprocess.run(list(map(str,[fm,'gsm-libgsm-decode',*args])),input=raw,capture_output=True,timeout=10)
        need(r.returncode!=0 and not r.stdout,'accepted '+k);rejected.append(k)
    print(json.dumps(dict(profile='named native GSM FR libgsm-compatible decode only; not internal FFmpeg gsm parity',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,independent_libgsm_sha=LIBGSM_SHA,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
