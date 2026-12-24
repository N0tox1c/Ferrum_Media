#!/usr/bin/env python3
"""8 kHz GSM-FR streaming encode: native wire vs libgsm and FFmpeg 9.1 PCM."""
import argparse,ctypes,json,struct,subprocess
from pathlib import Path
from check_wave03 import run,sha,need

# Generated from libgsm on each deterministic integer sequence; raw packet + decoded PCM hashes.
GOLD={'silence': ['d24b07773f0ac1ddf02ca11f0d6b6fafced12ec294c928d04ea8ec9c5ab14b8f', '3fd832cfb0407cf5022dc0f82c1dcb66d381a4a65df3d8bf2ab0904c40fa4e7a'], 'impulses': ['540f8158f9889f1923ff489161d3aab8b35022dcbae01574dd2cf2935e993b03', '34508d88ceb521bb530db6ac3b78a7adeaa1e31aa187b6e2a537978ef3d378d1'], 'noise': ['a2811088cdb6a75d0ca4c8c931b4d49c5b851b5116147e68df7a208215c7ba5e', '6fe2a0bd5908af120fef3d5008bb6134554d64a79d76aea7a387401fd87784e6'], 'low': ['bf55334678041fa778eee6c307cbad3529068a2ede93704412f284868fb6fd6a', '03bfcfc1610bcb5ac6be7403e940644c05038c067529401514d16c9584b96e1a'], 'edges': ['374b1e804edbe4a18e4bcf37c7f3002d7632884ce842a2a9384aaf07937878ef', '821b6375ffd75fd30d88eb00c268c24504669c70dff0c57e459ae5085cecfeda']}
LIBGSM_SHA='48b02117a3edb6834a2063e1f17fb1e50ac8354e1a9c309b20303ef47294c2aa'
def material(kind,n):
    state=0x8c954a3e;out=bytearray()
    for i in range(160*n):
        state=(1664525*state+1013904223)&0xffffffff
        if kind=='silence':v=0
        elif kind=='impulses':v=(32760 if i%7 else -32768) if i%157==3 else 0
        elif kind=='noise':v=(state>>16)-32768
        elif kind=='low':v=((state>>23)-256)*8
        elif kind=='edges':v=[-32768,32767,0,-1,1,7,8,32760][(i//17)%8]
        else:raise ValueError(kind)
        out.extend(struct.pack('<h',v))
    return bytes(out)
def libwire(library,raw):
    need(sha(library.read_bytes())==LIBGSM_SHA,'libgsm pin mismatch')
    lib=ctypes.CDLL(str(library.resolve()))
    lib.gsm_create.argtypes=[];lib.gsm_create.restype=ctypes.c_void_p
    lib.gsm_encode.argtypes=[ctypes.c_void_p,ctypes.POINTER(ctypes.c_short),ctypes.POINTER(ctypes.c_ubyte)]
    lib.gsm_encode.restype=None;lib.gsm_destroy.argtypes=[ctypes.c_void_p];lib.gsm_destroy.restype=None
    h=lib.gsm_create();need(h,'allocation failed')
    try:
        out=bytearray()
        for i in range(0,len(raw),320):
            pcm=(ctypes.c_short*160)(*struct.unpack('<160h',raw[i:i+320]))
            wire=(ctypes.c_ubyte*33)();lib.gsm_encode(h,pcm,wire);out+=wire
        return bytes(out)
    finally:lib.gsm_destroy(h)

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for n in ('candidate','ffmpeg','ffprobe'):
        p.add_argument('--'+n,required=True,type=Path);p.add_argument('--'+n+'-sha',required=True)
    p.add_argument('--reference-libgsm',type=Path,help='optional regeneration; pinned libgsm shared library')
    a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
    for b,n in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
        need(sha(b.read_bytes())==getattr(a,n+'_sha'),'pin mismatch: '+n)
        if b!=fm:need(run([b,'-version']).startswith((n+' version 9.1 ').encode()),'wrong reference')
    cases=[];rejects=[]
    for kind,n in [('silence',3),('impulses',29),('noise',31),('low',19),('edges',23)]:
        raw=material(kind,n);bits=run([fm,'gsm-encode',8000,1,-160],raw)
        need(len(bits)==33*n and all(b>>4==13 for b in bits[::33]),'wrong GSM-FR framing')
        need(sha(bits)==GOLD[kind][0],'differs from independent libgsm: '+kind)
        if a.reference_libgsm:need(bits==libwire(a.reference_libgsm,raw),'libgsm regeneration mismatch')
        decoded=run([ff,'-v','error','-f','gsm','-i','pipe:','-c:a','pcm_s16le','-f','s16le','pipe:1'],bits)
        need(len(decoded)==len(raw) and sha(decoded)==GOLD[kind][1],'oracle cross-decode mismatch')
        cases.append(dict(signal=kind,frames=n,samples=160*n,wire_sha=sha(bits),decoded_sha=sha(decoded)))
    for name,args,raw in [('rate',[16000,1,0],bytes(320)),('stereo',[8000,2,0],bytes(640)),('tail',[8000,1,0],bytes(321)),('pts_overflow',[8000,1,2**63-155],bytes(320)),('empty',[8000,1,0],b'')]:
        r=subprocess.run(list(map(str,[fm,'gsm-encode',*args])),input=raw,capture_output=True,timeout=10)
        need(r.returncode!=0 and not r.stdout,'accepted '+name);rejects.append(name)
    print(json.dumps(dict(profile='GSM FR raw 33-byte 8kHz mono encode only',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,independent_libgsm_sha=LIBGSM_SHA,libgsm_replayed=bool(a.reference_libgsm),cases=cases,rejected=rejects),indent=2))
if __name__=='__main__':main()
