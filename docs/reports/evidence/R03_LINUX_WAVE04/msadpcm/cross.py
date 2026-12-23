from oracle import *
import struct,math,sys,random,json
from pathlib import Path
w=Path(__file__).parent
H=lambda b:hashlib.sha256(b).hexdigest()
assert H(R.read_bytes())=='fa56dcc7542a9926271548d41c536f5579ddbd108549691042ae981e5ff02651'
real=len(sys.argv)>1
tool=Path(sys.argv[1]) if real else w/'direct'
def rust(a,s,c):return run([tool,a,'adpcm_ms',8000,c] if real else [tool,a,c],s)
def chunks(blob):
    p=12;r={}
    while p<len(blob):
        tag,n=struct.unpack_from('<4sI',blob,p);r[tag]=blob[p+8:p+8+n];p+=8+n+(n%2)
    return r
cases=[]
for c in [1,2]:
  align=256;n=2+2*(align-7*c)//c
  for kind in ['sine','noise','step']:
    rng=random.Random(778+c)
    vals=[int(23678*math.sin(0.61*k+0.07*i)+3900*math.cos(0.041*i)) if kind=='sine' else
          rng.randint(-32000,32000) if kind=='noise' else (32767 if (i*3+k)%11<6 else -32768)
          for i in range(n*2)for k in range(c)]
    raw=struct.pack('<%dh'%len(vals),*vals)
    file=w/f'ms-{kind}-{c}.wav'
    run([R,'-nostdin','-v','error','-y','-f','s16le','-ar',8000,'-ac',c,'-i','pipe:0','-c:a','adpcm_ms','-block_size',align,file],raw)
    blocks=chunks(file.read_bytes())[b'data']
    assert len(blocks)==align*2
    rust_pcm=b''.join(rust('decode',blocks[pos:pos+align],c) for pos in [0,align])
    ref_pcm=run([R,'-v','error','-i',file,'-c:a','pcm_s16le','-f','s16le','pipe:1'],b'')
    assert rust_pcm==ref_pcm and len(rust_pcm)==len(raw),('upstream block differs',kind,c)
    native_blocks=[]; native_dec=[]
    for f in [0,1]:
      block=rust('encode',raw[f*n*c*2:(f+1)*n*c*2],c)
      assert len(block)==align
      ours=rust('decode',block,c); theirs=read(block,c)
      assert ours==theirs and len(ours)==n*c*2,('rust block differs',kind,c)
      assert ours[:4*c]==raw[f*n*c*2:f*n*c*2+4*c]
      native_blocks.append(block);native_dec.append(ours)
    cases.append(dict(signal=kind,channels=c,blocks_each_direction=2,samples_each_direction=len(vals),ref_pcm=H(rust_pcm),native_pcm=H(b''.join(native_dec)),native_coded=H(b''.join(native_blocks))))
predicates=0
for c in [1,2]:
  for i in range(7):
    indexes=[(i+j)%7 for j in range(c)]
    b=bytes(indexes)+struct.pack('<%dh'%c,*([31,17][:c]))+struct.pack('<%dh'%c,*([-109,502][:c]))+struct.pack('<%dh'%c,*([21,-71][:c]))+bytes.fromhex('0123456789abcdef')
    assert rust('decode',b,c)==read(b,c),(c,i)
    predicates+=1
o={'ref_version':run([R,'-version'],b'').decode().splitlines()[0],'reference_sha':H(R.read_bytes()),'driver':str(tool),'driver_sha':H(tool.read_bytes()),'result':'PASS','hand_cross_predictors':predicates,'cases':cases}
name='catalog' if real else 'direct';(w/f'{name}-cross.json').write_text(json.dumps(o,indent=2)); print(name,len(cases),'audio cases',sum(x['samples_each_direction'] for x in cases),'samples each direction;',predicates,'extra prescribed header tests')
