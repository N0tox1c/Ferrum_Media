"""EIA-608 field-one CC <-> SMPTE-436M minimal CDP vs FFmpeg 9.1."""
import argparse,hashlib,json,subprocess,struct,tempfile,zlib
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,data=b''):return subprocess.check_output(cmd,input=data,stderr=subprocess.PIPE,timeout=60)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
def wire(rows):return b''.join(struct.pack('<H',len(x))+x for x in rows)
def oracle(path,options,reverse=False):
 cmd=[a.ffmpeg,'-v','error','-i',str(path),'-map','0:s','-c','copy','-bsf:s','eia608_to_smpte436m='+options+(',smpte436m_to_eia608' if reverse else '')]
 data=run(cmd+['-f','data','pipe:1']);crc=run(cmd+['-f','framecrc','pipe:1']).decode()
 out=[];pos=0
 for line in crc.splitlines():
  if line.startswith('#'):continue
  q=line.split(',');n=int(q[4]);v=data[pos:pos+n];assert len(v)==n and zlib.adler32(v,0)==int(q[5],16);out.append(v);pos+=n
 assert pos==len(data);return out
def dump(s):return bytes.fromhex(''.join(line.split(': ',1)[1].split('  ',1)[0].replace(' ','') for line in s.strip().splitlines()))
cases=[];reject=[];saved=[]
# Invented technical CC control/character words; no captured broadcasts.
with tempfile.TemporaryDirectory() as td:
 path=Path(td)/'test.scc';words=['9420','94ae','c8e5','ecec','ef80','942f','942c']
 lines=['Scenarist_SCC V1.0','']
 for i,n in enumerate((1,2,7,16,31)):
  lines+=[f'00:00:0{i}:00\t'+' '.join(words[(j+i)%len(words)] for j in range(n)),'']
 path.write_text('\n'.join(lines)+'\n')
 meta=json.loads(run([a.ffprobe,'-v','error','-show_packets','-show_data','-show_data_hash','SHA256','-of','json',str(path)]))
 src=[dump(q['data']) for q in meta['packets']];assert all(sha(v)==q['data_hash'].split(':')[1] for v,q in zip(src,meta['packets']))
 assert [len(x)//3 for x in src]==[1,2,7,16,31]
 for rate_code,rate in enumerate(('24000/1001','24','25','30000/1001','30','50','60000/1001','60'),1):
  for wrapping,name in enumerate(('vanc_frame','vanc_field_1','vanc_field_2','vanc_progressive_frame'),1):
   line=9+wrapping;seq=65534 if rate_code%2 else 123
   opts=f'line_number={line}:wrapping_type={name}:sample_coding=8bit_luma:initial_cdp_sequence_cntr={seq}:cdp_frame_rate={rate}'
   expected=oracle(path,opts);back=oracle(path,opts,True);assert back==src
   got=run([a.candidate,'cc436m-encode65',str(line),str(wrapping),str(rate_code),str(seq)],wire(src));assert got==wire(expected)
   ret=run([a.candidate,'cc436m-decode65'],wire(expected));assert ret==wire(back)
   cases.append([line,wrapping,rate_code,seq,len(expected),sha(got),sha(ret)])
   saved.append(expected[0])
b=saved[0]
for label,raw in [('empty',b''),('truncated-record',b'\x03\0\xfc'),('empty-record',wire([b''])),('bad-triplet',wire([b'\xfc\x94'])),('field2',wire([b'\xfd\x94\x20'])),('bad-parity',wire([b'\xfc\0\x20'])),('too-many',wire([b'\xfc\x94\x20'*32]))]:
 r=subprocess.run([a.candidate,'cc436m-encode65','9','1','4','0'],input=raw,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append(['encode',label])
for label,raw in [('empty',b''),('truncated',wire([b[:-1]])),('tail',wire([b+b'\0'])),('line-count',wire([b[:1]+b'\2'+b[2:]])),('wrapping',wire([b[:4]+b'\0'+b[5:]])),('coding',wire([b[:5]+b'\5'+b[6:]])),('sample-count',wire([b[:7]+bytes([b[7]^1])+b[8:]])),('array-size',wire([b[:11]+bytes([b[11]^1])+b[12:]])),('element-size',wire([b[:15]+b'\2'+b[16:]])),('did',wire([b[:16]+b'\0'+b[17:]])),('cdp-length',wire([b[:18]+b'\0'+b[19:]])),('cdp-sync',wire([b[:19]+b'\0'+b[20:]])),('rate-code',wire([b[:22]+b'\x0f'+b[23:]])),('checksum',wire([b[:25]+bytes([b[25]^1])+b[26:]])),('padding',wire([b[:-1]+b'\x01']))]:
 r=subprocess.run([a.candidate,'cc436m-decode65'],input=raw,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append(['decode',label])
for w,rate in ((0,1),(5,1),(1,0),(1,9)):
 r=subprocess.run([a.candidate,'cc436m-encode65','9',str(w),str(rate),'0'],input=wire(src),capture_output=True,timeout=10);assert r.returncode and not r.stdout;reject.append(['config',w,rate])
print(json.dumps(dict(profile='EIA608 field1 valid parity 1..31 cc_data triples <-> single 8-bit luma SMPTE436M VANC with minimal CDP, eight standard rates, counter wrap; no field2/CEA708 services/timecode/multiline',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
