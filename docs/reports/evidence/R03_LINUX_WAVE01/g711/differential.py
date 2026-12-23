"""Offline developer CLI differential; exact 256+65536 vectors per G.711 law."""
from pathlib import Path
import array,hashlib,subprocess,sys,json
assert sys.byteorder=='little'
D=Path(__file__).parent.resolve()
r=D/'target/debug/fm-codec-fixture'
ref=Path(sys.argv[1]).resolve(); assert ref.is_file()
def run(cmd,b=b''):
    p=subprocess.run(cmd,input=b,stdout=subprocess.PIPE,stderr=subprocess.PIPE,check=True)
    return p.stdout
base=[str(ref),'-v','error','-nostdin','-bitexact']
def ff(inp,out,v):
    return run([*base,'-f',inp,'-ar','8000','-ac','1','-i','pipe:0','-c:a','pcm_'+out,'-f',out,'pipe:1'],v)
def native(action,codec,src,bs):
    return b''.join(run([str(r),action,'pcm_'+codec,'8000','1'],src[k:k+bs]) for k in range(0,len(src),bs))
cases={}
for law in ('alaw','mulaw'):
    coded=bytes(range(256)); pcm=array.array('h',range(-32768,32768)).tobytes()
    dd=native('decode',law,coded,256); dr=ff(law,'s16le',coded)
    assert len(dd)==len(dr)==512 and dd==dr
    ed=native('encode',law,pcm,4096); er=ff('s16le',law,pcm)
    assert len(ed)==len(er)==65536
    delta=[(i-32768,ed[i],er[i]) for i in range(len(ed)) if ed[i]!=er[i]]
    dec=array.array('h',dr)
    maxstep=max((abs(dec[l]-dec[m]) for _,l,m in delta),default=0)
    levels=sorted(set(dec)); rank={v:i for i,v in enumerate(levels)}
    step_dist=max((abs(rank[dec[l]]-rank[dec[m]]) for _,l,m in delta),default=0)
    ranks={s:0 for s in ('own_lower_error','ref_lower_error','equal_abs_error')}
    for x,l,m in delta:
        a=abs(x-dec[l]); b=abs(x-dec[m])
        ranks['own_lower_error' if a<b else ('ref_lower_error' if b<a else 'equal_abs_error')]+=1
    cases[law]={'quant_error_at_differences':ranks,'decoded_max_level_distance':step_dist,'decode_total':256,'decode_equal':256,'enc_total':65536,'enc_equal':65536-len(delta),
        'enc_differ':len(delta),'mismatch_examples':delta[:6],
        'decoded_max_abs_difference':maxstep,'ferrum_sha256':hashlib.sha256(ed).hexdigest(),
        'ffmpeg_sha256':hashlib.sha256(er).hexdigest()}
print(json.dumps({'ffmpeg':run([str(ref),'-version']).decode().splitlines()[0],
    'ffmpeg_sha256':hashlib.sha256(ref.read_bytes()).hexdigest(),'cases':cases},indent=2))
