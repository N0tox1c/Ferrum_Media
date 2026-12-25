"""CRC-checked non-interlaced PNG elementary parser vs pinned FFprobe 9.1."""
import argparse,hashlib,json,subprocess,struct,zlib
from pathlib import Path
p=argparse.ArgumentParser()
for k in ('candidate','candidate-sha','ffmpeg','ffmpeg-sha','ffprobe','ffprobe-sha'):p.add_argument('--'+k,required=True)
a=p.parse_args()
def sha(b):return hashlib.sha256(b).hexdigest()
for k in ('candidate','ffmpeg','ffprobe'):assert sha(Path(getattr(a,k)).read_bytes())==getattr(a,k+'_sha')
def run(cmd,data=b''):return subprocess.check_output(cmd,input=data,stderr=subprocess.PIPE,timeout=60)
for v,n in [(a.ffmpeg,'ffmpeg'),(a.ffprobe,'ffprobe')]:assert run([v,'-version']).startswith((n+' version 9.1 ').encode())
SIG=b'\x89PNG\r\n\x1a\n'
def chunk(tag,b):return struct.pack('>I',len(b))+tag+b+struct.pack('>I',zlib.crc32(tag+b))
def picture(w,h,c,depth,split,seed):
 lanes={0:1,2:3,6:4}[c]*depth//8
 data=b''.join(b'\0'+bytes((29*i+17*y+seed)%256 for i in range(w*lanes)) for y in range(h))
 head=chunk(b'IHDR',struct.pack('>IIBBBBB',w,h,depth,c,0,0,0))
 raw=zlib.compress(data);parts=[raw] if not split else [raw[:len(raw)//2],raw[len(raw)//2:]]
 return SIG+head+(chunk(b'pHYs',struct.pack('>IIB',2835,2835,1)) if split else b'')+b''.join(chunk(b'IDAT',v) for v in parts)+chunk(b'IEND',b'')
cases=[];reject=[]
for w,h in ((13,19),(32,30)):
 for c in (0,2,6):
  for depth in (8,16):
   for split in (False,True):
    frames=[picture(w,h,c,depth,split,i*53) for i in range(3)];wire=b''.join(frames)
    pkt=json.loads(run([a.ffprobe,'-v','error','-f','png_pipe','-show_packets','-show_entries','packet=size,data_hash','-show_data_hash','SHA256','-of','json','pipe:0'],wire))['packets']
    assert [(int(q['size']),q['data_hash']) for q in pkt]==[(len(q),'SHA256:'+sha(q)) for q in frames]
    expected=b''.join(struct.pack('<I',len(q))+q for q in frames)
    for n in (1,2,7,128,4096,65536):
     got=run([a.candidate,'png-parse59',str(n)],wire);assert got==expected
     cases.append([w,h,c,depth,split,n,len(frames),sha(got)])
b=picture(13,19,2,8,False,0);hdr=b[8:33];end=b[-12:];dat=b[33:-12]
for label,wire in [('empty',b''),('truncated',b[:-1]),('tail',b+b'x'),('junk-between',b+b'x'+b),('crc',b[:20]+bytes([b[20]^1])+b[21:]),('signature',b'x'+b[1:]),('no-header',SIG+dat+end),('duplicate-header',SIG+hdr+hdr+dat+end),('no-idat',SIG+hdr+end),('empty-idat',SIG+hdr+chunk(b'IDAT',b'')+end),('bad-end',SIG+hdr+dat+chunk(b'IEND',b'x')),('apng',SIG+hdr+chunk(b'acTL',b'\0'*8)+dat+end),('ancillary',SIG+hdr+chunk(b'tEXt',b'k\0v')+dat+end),('phys-after',SIG+hdr+dat+chunk(b'pHYs',b'\0'*9)+end),('shape-change',b+picture(14,19,2,8,False,0)),('oversize',SIG+hdr+struct.pack('>I',0x800000)+b'IDAT'),('interlace',SIG+chunk(b'IHDR',hdr[8:-5]+b'\1')+dat+end),('depth',SIG+chunk(b'IHDR',hdr[8:16]+bytes([4])+hdr[17:-4])+dat+end)]:
 for n in (1,7,65536):
  r=subprocess.run([a.candidate,'png-parse59',str(n)],input=wire,capture_output=True,timeout=10);assert r.returncode and not r.stdout,label;reject.append([label,n])
print(json.dumps(dict(profile='fixed IHDR grayscale/RGB/RGBA 8/16bit noninterlaced PNG structural CRC framing, optional pHYs before IDAT; no inflate/APNG/other ancillary',candidate=a.candidate_sha,ffmpeg=a.ffmpeg_sha,ffprobe=a.ffprobe_sha,cases=cases,reject=reject)))
