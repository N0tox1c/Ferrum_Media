#!/usr/bin/env python3
"""Authored HCOM Huffman trees, direct and delta, exact FFmpeg9.1 packet oracle."""
import argparse,random,json,subprocess,struct
from pathlib import Path
from check_wave06 import run,sha,need,hexdump

def pack(b):return struct.pack('<H',len(b))+b

def extra(tree,mode,seed):
 return struct.pack('>HI',len(tree),mode)+b''.join(struct.pack('>hh',a,b) for a,b in tree)+bytes([seed])

def hcom(tree,mode,seed,raw,div,n):
 # Independent MacBinary data fork, exactly the coded data (no MacBinary
 # alignment tail because FFmpeg's HCOM demuxer otherwise reads padding).
 checksum=sum(int.from_bytes(raw[i:i+4],'big') for i in range(0,len(raw),4))&0xffffffff
 d=b'HCOM'+struct.pack('>IIIIH',n+1,checksum,mode,div,len(tree))+b''.join(struct.pack('>hh',a,b) for a,b in tree)+bytes([0,seed])+raw
 h=bytearray(128);h[:3]=b'\0\1A';h[65:69]=b'FSSD';h[83:87]=struct.pack('>I',len(d))
 return bytes(h)+d

def balanced(depth,rng,scramble):
 nodes=[];codes=[];values=rng.sample(range(256),2**depth)
 def branch(d,path):
  i=len(nodes);nodes.append(None)
  if d==0:
   v=values[len(codes)];nodes[i]=(-1,v);codes.append((path,v))
  else:
   a=branch(d-1,path+'0');b=branch(d-1,path+'1');nodes[i]=(a,b)
  return i
 branch(depth,'')
 if scramble:
  order=[0]+rng.sample(list(range(1,len(nodes))),len(nodes)-1)
  where={old:new for new,old in enumerate(order)}
  nodes=[nodes[i] if nodes[i][0]==-1 else (where[nodes[i][0]],where[nodes[i][1]]) for i in order]
 return nodes,dict(codes)

def encode_by_codes(codes,bits):
 n=len(bits);need(n%8==0,'byte alignment')
 raw=bytes(int(bits[i:i+8],2) for i in range(0,n,8))
 p='';symbols=[]
 for q in bits:
  p+=q
  if p in codes:symbols.append(codes[p]);p=''
 need(not p,'whole prefix boundary')
 return raw,symbols

def raw_values(symbols,mode,seed):
 out=[];v=seed
 for x in symbols:
  v=(v+x)&255 if mode else x
  out.append(v)
 return bytes(out)

def main():
 p=argparse.ArgumentParser(description=__doc__)
 for name in ('candidate','ffmpeg','ffprobe'):p.add_argument('--'+name,required=True,type=Path);p.add_argument('--'+name+'-sha',required=True)
 a=p.parse_args();fm,ff,fp=(getattr(a,n).resolve() for n in ('candidate','ffmpeg','ffprobe'))
 for b,name in ((fm,'candidate'),(ff,'ffmpeg'),(fp,'ffprobe')):
  need(sha(b.read_bytes())==getattr(a,name+'_sha'),'pin mismatch')
  if name!='candidate':need(run([b,'-version']).startswith((name+' version 9.1 ').encode()),'wrong reference')
 cases=[];rejected=[]
 for div,rate in [(1,22050),(2,11025),(3,7350),(4,5512)]:
  for mode in [0,1]:
   for shape,count in [('pair',16),('balanced2',48),('balanced4',64),('full256',8192),('mixed',48)]:
    rng=random.Random(13790+div+mode+count)
    seed=[0,127,255,128][div-1]
    if shape=='mixed':
     tree=[(1,2),(-1,133),(3,4),(-1,0),(-1,255)];codes={'0':133,'10':0,'11':255}
     # Each independently authored motif contains exactly four bits and
     # an integral number of variable-length Huffman codewords.
     bits=''.join(rng.choice(['0100','1011','1100','0010']) for _ in range(count*2))
     wire,symbols=encode_by_codes(codes,bits)
    else:
     depth={'pair':1,'balanced2':2,'balanced4':4,'full256':8}[shape]
     tree,codes=balanced(depth,rng,True)
     wire=rng.randbytes(count)
     bits=''.join(f'{v:08b}' for v in wire);_,symbols=encode_by_codes(codes,bits)
    expect=raw_values(symbols,mode,seed)
    data=hcom(tree,mode,seed,wire,div,len(symbols));cfg=extra(tree,mode,seed)
    j=json.loads(run([fp,'-v','error','-f','hcom','-show_packets','-show_streams','-show_data','-of','json','pipe:0'],data));s=j['streams'][0]
    need(s['codec_name']=='hcom' and s['sample_fmt']=='u8' and int(s['sample_rate'])==rate and s['channels']==1,'oracle stream identity')
    need(hexdump(s['extradata'])==cfg,'oracle dictionary identity')
    chunks=[hexdump(q['data']) for q in j['packets']];need(b''.join(chunks)==wire,'oracle coded packet identity')
    need(all(0<len(b)<=4096 for b in chunks),'oracle packet extent')
    ref=run([ff,'-v','error','-xerror','-f','hcom','-i','pipe:0','-c:a','pcm_u8','-f','u8','pipe:1'],data)
    need(ref==expect,f'independent expected PCM mismatch {rate=} {mode=} {shape=}')
    native=run([fm,'hcom-decode85',rate,1,-17],pack(cfg)+b''.join(map(pack,chunks)))
    need(native==ref,'native HCOM mismatch')
    # All constructed stream shapes close each byte on a code boundary.
    split=[wire[i:i+17] for i in range(0,len(wire),17)]
    need(run([fm,'hcom-decode85',rate,1,7],pack(cfg)+b''.join(map(pack,split)))==native,'packet split changed predictor')
    cases.append(dict(rate=rate,mode=mode,seed=seed,shape=shape,nodes=len(tree),packets=len(chunks),scalar_samples=len(ref),wire_sha=sha(wire),config_sha=sha(cfg),pcm_sha=sha(ref)))
 base=[(1,2),(-1,5),(-1,240)];cfg=extra(base,1,128);b=pack(cfg)+pack(bytes([0xa5]))
 bad=[]
 for label,t in [('cycle',[(0,2),(-1,5),(-1,240)]),('shared-child',[(1,1),(-1,5),(-1,240)]),
                 ('unreachable',[(1,2),(-1,5),(-1,240),(-1,0),(-1,1)]),
                 ('leaf-root',[(-1,0),(-1,5),(-1,240)]),('negative-child',[(-2,2),(-1,5),(-1,240)]),
                 ('out-of-range-child',[(1,3),(-1,5),(-1,240)]),('duplicate-leaf',[(1,2),(-1,5),(-1,5)]),
                 ('out-of-range-leaf',[(1,2),(-1,5),(-1,256)])]:
  bad.append((label,22050,1,0,pack(extra(t,1,128))+pack(b'x')))
 # A 33-level comb is structurally valid but outside this bounded profile.
 deep=[]
 for i in range(33):deep.extend([(2*i+1,2*i+2),(-1,i)])
 deep.append((-1,255))
 bad.append(('depth',22050,1,0,pack(extra(deep,1,128))+pack(b'x')))
 var=[(1,2),(-1,133),(3,4),(-1,0),(-1,255)]
 bad.extend([('mode',22050,1,0,pack(extra(base,2,128))+pack(b'x')),
   ('dictionary-tail',22050,1,0,pack(cfg+b'x')+pack(b'x')),('dictionary-truncated',22050,1,0,pack(cfg[:-1])+pack(b'x')),
   ('empty',22050,1,0,b''),('truncated-prefix',22050,1,0,b'x'),('truncated-dictionary',22050,1,0,pack(cfg)[:-1]),
   ('missing-packet',22050,1,0,pack(cfg)),('empty-packet',22050,1,0,pack(cfg)+pack(b'')),
   ('incomplete-code',22050,1,0,pack(extra(var,1,128))+pack(b'\x01')),
   ('oversize-packet',22050,1,0,pack(cfg)+pack(bytes(4097))),('truncated-packet',22050,1,0,b[:-1]),
   ('rate',48000,1,0,b),('channels',22050,2,0,b),('clock-overflow',22050,1,2**63-2,b),
   ('trailing',22050,1,0,b+b'x'),('oversized-fixture',22050,1,0,bytes(256*1024+1))])
 for label,rate,ch,t,data in bad:
  res=subprocess.run([fm,'hcom-decode85',str(rate),str(ch),str(t)],input=data,capture_output=True,timeout=60)
  need(res.returncode!=0 and not res.stdout,'invalid acceptance '+label);rejected.append(label)
 print(json.dumps(dict(profile='HCOM mono U8, direct and modulo delta, whole-code byte-aligned packets, full bounded dictionaries, 5512/7350/11025/22050Hz. Initial seed not emitted at codec boundary; no HCOM container parsing or encoder.',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,rejected=rejected),indent=2))
if __name__=='__main__':main()
